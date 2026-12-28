import { cookies, listen as listenToRequests } from "./sent.js";
import { listen as listenToMenu } from "./menu.js";
import { ask } from "./some.js";
import { listOf, listen as listenToTabs, look } from "./tabs.js";
import { giveBack, listen as listenToDownloads } from "./take.js";
import { shown } from "./found.js";
import { isYouTube } from "./youtube.js";

// The browser only wakes the extension for what it listens to right away.
listenToRequests();
listenToTabs();
listenToDownloads();
listenToMenu();

chrome.action.setBadgeBackgroundColor({ color: "#abd290" });
chrome.action.setBadgeTextColor({ color: "#183706" });

/** The page in `tab`, with what its site is called. */
async function pageOf(tab) {
  const { url, title } = await chrome.tabs.get(tab);
  const site = await chrome.tabs.sendMessage(tab, { ask: "site" }, { frameId: 0 }).catch(() => "");
  return { url, title, site };
}

/** Gives the entry `id` of what is found in `tab` to Some. */
async function save(tab, id) {
  const [kept, page] = [await look(tab), await pageOf(tab)];
  const item = Object.values(kept.items).find((it) => it.id === id);
  const entry = shown(kept, page).entries.find((it) => it.id === id);
  if (!item || !entry) return { ok: false, why: "gone" };
  const { url, kind, size, list, headers = {} } = item;
  const all = [url, ...(list?.hosts ?? []), ...(list?.qualities ?? []).map((it) => it.url)];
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
  });
}

const answers = {
  found: async ({ tab }) => {
    const page = await pageOf(tab);
    return isYouTube(page.url) ? { isYouTube: true } : shown(await look(tab), page);
  },
  save: ({ tab, id }) => save(tab, id),
  hello: () => ask({ do: "hello" }),
  open: () => ask({ do: "open" }),
  back: ({ taken }) => giveBack(taken),
};

// Only the popup asks: pages have no tab of their own there.
chrome.runtime.onMessage.addListener((message, sender, answer) => {
  if (sender.id !== chrome.runtime.id || !sender.url?.startsWith(chrome.runtime.getURL("")) || !answers[message.ask]) return;
  answers[message.ask](message).then(answer, (error) => answer({ ok: false, why: error.message }));
  return true;
});
