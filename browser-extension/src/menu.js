// "Download with Some" in the browser's menu, for a link, a video, or a sound.

import { isOn } from "./on.js";
import { give } from "./take.js";
import { isYouTube } from "./youtube.js";

const ID = "give";

export const show = (visible) => chrome.contextMenus.update(ID, { visible }).catch(() => {});

export async function create() {
  await chrome.contextMenus.removeAll();
  chrome.contextMenus.create({
    id: ID,
    title: chrome.i18n.getMessage("menu"),
    contexts: ["link", "video", "audio"],
    targetUrlPatterns: ["http://*/*", "https://*/*"],
    visible: await isOn(),
  });
}

export function listen() {
  // The browser only knows where a menu's entry is shown, not where it isn't. The button goes down before
  // the menu opens, so there is time to take it out for that one menu.
  chrome.runtime.onMessage.addListener(({ is, url }, { tab, url: page }) => {
    if (!tab || is !== "menu" || ![url, page, tab.url].some(isYouTube)) return;
    void show(false);
    setTimeout(async () => show(await isOn()), 1000);
  });
  chrome.contextMenus.onClicked.addListener(({ linkUrl, srcUrl, pageUrl, frameUrl }) => {
    // A menu that was opened with a key has it still.
    if ([linkUrl, srcUrl, pageUrl, frameUrl].some(isYouTube)) return;
    void give({ url: linkUrl ?? srcUrl, page: pageUrl });
  });
}
