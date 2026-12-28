// Whether the extension does anything. What is turned off isn't on any page and hears nothing of the network.

/** What runs on each page from its start. A page keeps what it was opened with until it is loaded anew. */
const SCRIPTS = [
  {
    id: "page",
    js: ["src/page.js"],
    world: "MAIN",
    excludeMatches: ["*://*.youtube.com/*", "*://*.youtube-nocookie.com/*", "*://youtu.be/*"],
  },
  { id: "bridge", js: ["src/bridge.js"] },
].map((script) => ({ ...script, matches: ["<all_urls>"], runAt: "document_start", allFrames: true, matchOriginAsFallback: true }));

export const isOn = async () => (await chrome.storage.local.get({ on: true })).on;

/** When it was turned on in this session, if it was. */
export const since = async () => (await chrome.storage.session.get({ since: 0 })).since;

export const keep = async (on) => {
  await chrome.storage.local.set({ on });
  if (on) await chrome.storage.session.set({ since: Date.now() });
};

/** Puts the scripts on the pages that are opened from now on, or no longer. */
export async function place(on) {
  await chrome.scripting.unregisterContentScripts();
  if (on) await chrome.scripting.registerContentScripts(SCRIPTS);
}
