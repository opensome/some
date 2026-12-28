// What each tab has loaded. The browser ends the extension when it rests, so it is kept outside of it.

import { isNamed, kindOf, place, shown, spot } from "./found.js";
import { read } from "./hls.js";
import { isOn } from "./on.js";
import { sent } from "./sent.js";
import { isYouTube } from "./youtube.js";

/** Lists are a few hundred KB at most. All that is kept may be 10 MB. */
const LARGEST_LIST = 1 << 20;
const MOST = 60;

const key = (tab) => `tab:${tab}`;
const listKey = (tab, id) => `list:${tab}:${id}`;

// One change after another, as each reads what is kept before it writes.
let last = Promise.resolve();
const inTurn = (work) => (last = last.then(work).catch((error) => console.warn(error)));

export const look = async (tab) => (await chrome.storage.session.get(key(tab)))[key(tab)] ?? { items: {}, drm: false };

const change = (tab, how) =>
  inTurn(async () => {
    // Pages that were opened before it was turned off go on telling.
    if (!(await isOn())) return;
    const kept = await look(tab);
    if (how(kept) === false) return;
    await chrome.storage.session.set({ [key(tab)]: kept });
    await count(tab, kept);
  });

async function count(tab, kept) {
  try {
    const { url } = await chrome.tabs.get(tab);
    const { entries } = shown(kept, { url });
    await chrome.action.setBadgeText({ tabId: tab, text: entries.length ? String(entries.length) : "" });
  } catch {
    // The tab is gone.
  }
}

export const forget = (tab) =>
  inTurn(async () => {
    const all = Object.keys(await chrome.storage.session.get(null));
    await chrome.storage.session.remove(all.filter((it) => it === key(tab) || it.startsWith(`list:${tab}:`)));
    await count(tab, { items: {} });
  });

export const forgetAll = () =>
  inTurn(async () => {
    const all = Object.keys(await chrome.storage.session.get(null));
    await chrome.storage.session.remove(all.filter((it) => /^(tab|list):/.test(it)));
    for (const { id } of await chrome.tabs.query({})) await count(id, { items: {} });
  });

const pathOf = async (tab) => {
  try {
    const { url } = await chrome.tabs.get(tab);
    return url && place(url);
  } catch {
    return undefined;
  }
};

/** Keeps what was found at `item.url`, or adds to what is known of it. */
async function add(tab, item) {
  const path = await pathOf(tab);
  await change(tab, (kept) => {
    const at = spot(item);
    const old = kept.items[at];
    if (!old && Object.keys(kept.items).length >= MOST) return false;
    // The address that came last works the longest.
    kept.items[at] = { id: old?.id ?? crypto.randomUUID(), ...old, ...item, isPlayed: old?.isPlayed || item.isPlayed, path };
  });
  return (await look(tab)).items[spot(item)];
}

/** What the browser says when the page that has made the list at `url` asks for its parts. */
function asPage(url) {
  const { origin } = new URL(url);
  return origin === "null" ? {} : { origin, referer: `${origin}/` };
}

export async function addList(tab, url, text, frame) {
  const list = read(text, url);
  if (!list) return;
  const { id } = (await add(tab, { kind: "stream", url, list, from: url, frame, isMeasured: false, headers: url.startsWith("blob:") ? asPage(url) : sent(url)?.headers })) ?? {};
  if (id && text.length <= LARGEST_LIST) {
    await inTurn(() => chrome.storage.session.set({ [listKey(tab, id)]: text }));
  }
}

/** Keeps how large the qualities of the list at `url` are, as `sizes` says in their order, and that it was asked. */
export const keepSizes = (tab, url, sizes) =>
  change(tab, ({ items }) => {
    const item = items[place(url)];
    if (item?.from !== url) return false;
    item.isMeasured = true;
    item.list.qualities.forEach((it, at) => sizes[at] && (it.size = sizes[at]));
  });

/** The text of a list, as the page got it. */
export const listOf = async (tab, id) => (await chrome.storage.session.get(listKey(tab, id)))[listKey(tab, id)];

/** Reads a list that the page's own scripts never saw, as the browser itself plays them, too. */
async function fetchList(tab, url, frame) {
  await new Promise((done) => setTimeout(done, 1500));
  const item = (await look(tab)).items[place(url)];
  // Another video may have been at the same place before.
  if (item?.list && (item.from === url || isNamed(url))) return;
  try {
    const answer = await fetch(url, { credentials: "include" });
    if (answer.ok) await addList(tab, url, await answer.text(), frame);
  } catch {
    // Some reads it later, in the page's name.
  }
}

function onAnswer({ tabId, frameId, url, initiator, statusCode, type: asked, responseHeaders }) {
  if (tabId < 0 || (statusCode !== 200 && statusCode !== 206)) return;
  // Its player is on other pages, too.
  if (isYouTube(url) || isYouTube(initiator)) return;
  const header = (name) => responseHeaders?.find((it) => it.name.toLowerCase() === name)?.value ?? "";
  const type = header("content-type");
  const size = Number(header("content-range").split("/")[1] || header("content-length")) || 0;
  const isPlayed = asked === "media";
  const kind = kindOf({ url, type, size, isPlayed });
  if (kind) {
    void add(tabId, { kind, url, type, size, isPlayed, headers: sent(url)?.headers });
    if (kind === "stream") void fetchList(tabId, url, frameId);
  }
}

/** Listens to what the network answers, or no longer does. */
export function hear(on) {
  chrome.webRequest.onHeadersReceived.removeListener(onAnswer);
  if (!on) return;
  chrome.webRequest.onHeadersReceived.addListener(
    onAnswer,
    { urls: ["http://*/*", "https://*/*"], types: ["xmlhttprequest", "media", "object", "other"] },
    ["responseHeaders", "extraHeaders"],
  );
}

export function listen() {
  chrome.runtime.onMessage.addListener((message, { tab, frameId }) => {
    if (!tab) return;
    if (message.is === "page") void forget(tab.id);
    else if (message.is === "drm") void change(tab.id, (kept) => void (kept.drm = true));
    else if (message.is === "list" && /^(https?|blob):/.test(message.url)) void addList(tab.id, message.url, message.list, frameId);
  });
  chrome.tabs.onUpdated.addListener((tab, { url }) => {
    if (url) void look(tab).then((kept) => count(tab, kept));
  });
  chrome.tabs.onRemoved.addListener((tab) => void forget(tab));
}
