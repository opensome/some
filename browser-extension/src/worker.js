import { cookies, hear as hearRequests } from "./sent.js";
import * as menu from "./menu.js";
import { isOn, keep, place, since } from "./on.js";
import { ask } from "./some.js";
import { forgetAll, hear as hearAnswers, listOf, listen as listenToTabs, look } from "./tabs.js";
import { shown } from "./found.js";
import { measure } from "./sizes.js";
import { giveBack, hear as hearDownloads } from "./take.js";
import { isYouTube } from "./youtube.js";

const hear = (on) => {
  hearRequests(on);
  hearAnswers(on);
  hearDownloads(on);
};

// The browser only wakes the extension for what it listens to right away, before it could look whether it is on.
hear(true);
void isOn().then((on) => on || hear(false));
listenToTabs();
menu.listen();

chrome.runtime.onInstalled.addListener(async () => {
  await menu.create();
  await place(await isOn());
});

async function turn(on) {
  await keep(on);
  hear(on);
  await Promise.all([place(on), menu.show(on), on || forgetAll()]);
}

chrome.action.setBadgeBackgroundColor({ color: "#abd290" });
chrome.action.setBadgeTextColor({ color: "#183706" });

/** The page in `tab`, with what its site is called, and whether it was opened before the extension was on. */
async function pageOf(tab) {
  const { url, title } = await chrome.tabs.get(tab);
  const { site = "", at = 0 } = (await chrome.tabs.sendMessage(tab, { ask: "site" }, { frameId: 0 }).catch(() => {})) ?? {};
  return { url, title, site, isOlder: /^https?:/.test(url) && (!at || at < (await since())) };
}

/** Gives the entry `id` of what is found in `tab` to Some, as it was picked, so that Some asks nothing. */
async function save(tab, id, pick) {
  const [kept, page] = [await look(tab), await pageOf(tab)];
  const item = Object.values(kept.items).find((it) => it.id === id);
  const entry = shown(kept, page).entries.find((it) => it.id === id);
  if (!item || !entry) return { ok: false, why: "gone" };
  const { url, kind, size, list, headers = {} } = item;
  const inside = [...(list?.qualities ?? []).map((it) => it.url), ...(list?.others ?? [])];
  const known = Object.values(kept.items).filter((it) => it !== item && inside.includes(it.url));
  const all = [url, ...inside, ...[item, ...known].flatMap((it) => it.list?.hosts ?? [])];
  // Nobody but the page can open what it has made itself.
  const own = known.filter((it) => it.url.startsWith("blob:")).map(async (it) => [it.url, await listOf(tab, it.id)]);
  return ask({
    do: "add",
    id: crypto.randomUUID(),
    kind,
    url,
    size,
    page: page.url,
    name: entry.name,
    headers: { "user-agent": navigator.userAgent, ...headers },
    cookies: await cookies(all, page.url),
    list: kind === "stream" ? await listOf(tab, id) : undefined,
    lists: Object.fromEntries(await Promise.all(own)),
    pick: kind === "stream" ? pick : undefined,
  });
}

const answers = {
  found: async ({ tab }) => {
    if (!(await isOn())) return { isOff: true };
    const page = await pageOf(tab);
    if (isYouTube(page.url)) return { isYouTube: true };
    // The popup shows them once they are there.
    void measure(tab);
    return { ...shown(await look(tab), page), isOlder: page.isOlder };
  },
  save: ({ tab, id, pick }) => save(tab, id, pick),
  hello: () => ask({ do: "hello" }),
  open: () => ask({ do: "open" }),
  back: ({ taken }) => giveBack(taken),
  turn: ({ on }) => turn(on),
};

// Only the popup asks: pages have no tab of their own there.
chrome.runtime.onMessage.addListener((message, sender, answer) => {
  if (sender.id !== chrome.runtime.id || !sender.url?.startsWith(chrome.runtime.getURL("")) || !answers[message.ask]) return;
  answers[message.ask](message).then(answer, (error) => answer({ ok: false, why: error.message }));
  return true;
});
