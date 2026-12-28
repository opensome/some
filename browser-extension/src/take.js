// Hands the browser's large downloads to Some, which goes on with them after the connection was lost.

import { nameIn } from "./found.js";
import { cookies, sent } from "./sent.js";
import { ask } from "./some.js";
import { isYouTube } from "./youtube.js";

/** What is smaller is there before it could break off. */
export const LARGE = 50 * 1000 * 1000;
/** The browser tells of the downloads it remembers, too, when it starts. */
const LATELY = 10_000;
/** What the browser was given back. It doesn't say of a new download yet that the extension asked for it. */
const returned = new Set();

export const isOn = async () => (await chrome.storage.local.get({ takes: true })).takes;

/** Whether Some should have a download that has just begun. */
export function isWanted(download, method = "GET", now = Date.now()) {
  const { url, finalUrl, state, startTime, endTime, byExtensionId, totalBytes, fileSize } = download;
  if (!/^https?:/.test(finalUrl || url) || byExtensionId || endTime || state !== "in_progress") return false;
  if (isYouTube(finalUrl || url)) return false;
  // What a form has sent can't be asked for a second time.
  if (method !== "GET" || Math.abs(now - Date.parse(startTime)) > LATELY) return false;
  // Without a size a server can't go on where it was either.
  return Math.max(totalBytes ?? -1, fileSize ?? -1) >= LARGE;
}

/** Gives the file at `url` to Some, as the browser asked for it. */
export async function give({ url, size, page, name }) {
  const id = crypto.randomUUID();
  const headers = { "user-agent": navigator.userAgent, ...(page && { referer: page }), ...sent(url)?.headers };
  const answer = await ask({ do: "add", id, kind: "file", url, size, page, name, headers, cookies: await cookies([url], page) });
  return { ...answer, id };
}

async function take(download) {
  if (returned.delete(download.url)) return;
  const url = download.finalUrl || download.url;
  const known = sent(url) ?? sent(download.url);
  if (!isWanted(download, known?.method) || !(await isOn())) return;
  // It rests until Some has it, so that it isn't lost if Some isn't there.
  try {
    await chrome.downloads.pause(download.id);
  } catch {
    return;
  }
  const size = Math.max(download.totalBytes, download.fileSize);
  const { ok, id, why } = await give({ url, size, page: known?.headers.referer ?? (download.referrer || undefined) });
  if (!ok) {
    await chrome.storage.session.set({ missed: { why, at: Date.now() } });
    return chrome.downloads.resume(download.id).catch(() => {});
  }
  await chrome.downloads.cancel(download.id).catch(() => {});
  await chrome.downloads.erase({ id: download.id }).catch(() => {});
  await chrome.storage.session.set({ taken: { id, url, name: fileName(url), at: Date.now() } });
  // It says where the download went. Not every browser lets it be opened so.
  await chrome.action.openPopup().catch(() => {});
}

/** What a file is called as far as its address says. Some learns more from the server. */
export function fileName(url) {
  const ending = new URL(url).pathname.match(/\.[a-z0-9]{1,8}$/i)?.[0] ?? "";
  return nameIn(url) ? nameIn(url) + ending : new URL(url).hostname;
}

/** Gives what Some has taken back to the browser. */
export async function giveBack({ id, url }) {
  await ask({ do: "drop", id });
  returned.add(url);
  await chrome.downloads.download({ url });
  await chrome.storage.session.remove("taken");
}

export const listen = () => chrome.downloads.onCreated.addListener((download) => void take(download));
