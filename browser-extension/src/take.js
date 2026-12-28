// Hands the browser's downloads to Some, which goes on with them after the connection was lost.

import { isOn } from "./on.js";
import { cookies, sent } from "./sent.js";
import { ask } from "./some.js";
import { isYouTube } from "./youtube.js";

/** What the browser was given back, by its address. */
const returned = new Set();

/** Whether Some can download what the browser is about to. */
export function isWanted({ url, finalUrl, byExtensionId, mime = "" }, method = "GET") {
  const from = finalUrl || url;
  if (!/^https?:/.test(from) || byExtensionId || isYouTube(from)) return false;
  // What a form has sent can't be asked for a second time.
  if (method !== "GET") return false;
  // A page that is saved, which Some takes for a link that leads nowhere.
  return !/^(text\/html|application\/xhtml|multipart\/related)/.test(mime);
}

const endingOf = (name) => name.match(/\.[a-z0-9]{1,8}$/i)?.[0].toLowerCase() ?? "";

/** The name the browser has for the file at `url`, unless its address says it is of another kind. */
export function nameFor(filename, url) {
  const name = filename.split(/[\\/]/).pop();
  const ending = endingOf(new URL(url).pathname);
  return name && (!ending || ending === endingOf(name)) ? name : undefined;
}

/** Gives the file at `url` to Some, as the browser asked for it. */
export async function give({ url, size, page, name }) {
  const id = crypto.randomUUID();
  const headers = { "user-agent": navigator.userAgent, ...(page && { referer: page }), ...sent(url)?.headers };
  const answer = await ask({ do: "add", id, kind: "file", url, size, page, name, headers, cookies: await cookies([url], page) });
  return { ...answer, id };
}

/** Gives a download to Some if it can have it. Says whether it did. */
async function take(download) {
  if (returned.delete(download.url) || !(await isOn())) return false;
  const url = download.finalUrl || download.url;
  const known = sent(url) ?? sent(download.url);
  if (!isWanted(download, known?.method)) return false;
  const size = Math.max(download.totalBytes ?? 0, download.fileSize ?? 0) || undefined;
  const page = known?.headers.referer ?? (download.referrer || undefined);
  const { ok, id } = await give({ url, size, page, name: nameFor(download.filename, url) });
  if (!ok) return false;
  await chrome.downloads.cancel(download.id).catch(() => {});
  await chrome.downloads.erase({ id: download.id }).catch(() => {});
  const name = download.filename.split(/[\\/]/).pop() || new URL(url).hostname;
  await chrome.storage.session.set({ taken: { id, url, name, at: Date.now() } });
  // It says where the download went. Not every browser lets it be opened so.
  await chrome.action.openPopup().catch(() => {});
  return true;
}

/** Gives what Some has taken back to the browser. */
export async function giveBack({ id, url }) {
  await ask({ do: "drop", id });
  returned.add(url);
  await chrome.downloads.download({ url });
  await chrome.storage.session.remove("taken");
}

// The browser asks what a file is to be called before it asks its user, and doesn't finish even the
// smallest one until it has the answer. So nothing is lost if Some isn't there.
function onNamed(download, suggest) {
  take(download)
    .catch((error) => console.warn(error))
    .then((isTaken) => isTaken || suggest());
  return true;
}

/** Takes the browser's downloads, or leaves them alone. */
export function hear(on) {
  chrome.downloads.onDeterminingFilename.removeListener(onNamed);
  if (on) chrome.downloads.onDeterminingFilename.addListener(onNamed);
}
