// Finds out how large the qualities of a video are. A list only says how much may come in a second at most, which
// is far more than what does.

import { chosen, pieces } from "./hls.js";
import { addList, keepSizes, listOf, look } from "./tabs.js";

/** How many parts are asked for of each quality, from all over the video */
const ASKED = 8;
const LONGEST = 8000;

/** Has the page itself ask, as some servers answer nobody else. */
const askPage = (tab, frame, message) => chrome.tabs.sendMessage(tab, message, { frameId: frame ?? 0 }).catch(() => {});

async function length(url) {
  try {
    const answer = await fetch(url, { credentials: "include", headers: { range: "bytes=0-0" }, signal: AbortSignal.timeout(LONGEST) });
    // It is only the header that matters.
    void answer.body?.cancel();
    if (answer.status === 206) return Number(answer.headers.get("content-range")?.split("/")[1]) || 0;
    return answer.ok ? Number(answer.headers.get("content-length")) || 0 : 0;
  } catch {
    return 0;
  }
}

/** The sizes of what is at `urls`, or 0 where the server doesn't say. */
async function lengths(tab, frame, urls) {
  const sizes = await Promise.all(urls.map(length));
  if (sizes.some(Boolean) || !urls.length) return sizes;
  return (await askPage(tab, frame, { ask: "lengths", urls })) ?? sizes;
}

/** The text of the list at `url`, which the player may not have needed so far. */
async function textOf(tab, frame, url) {
  const item = Object.values((await look(tab)).items).find((it) => it.url === url && it.list);
  const known = item && (await listOf(tab, item.id));
  if (known || !/^https?:/.test(url)) return known;
  let text;
  try {
    const answer = await fetch(url, { credentials: "include", signal: AbortSignal.timeout(LONGEST) });
    if (answer.ok) text = await answer.text();
  } catch {
    // The page may get it.
  }
  text ??= await askPage(tab, frame, { ask: "text", url });
  if (text) await addList(tab, url, text, frame);
  return text;
}

/** About how large all of `parts` are, from the sizes of some of them, or 0 if too few are known. */
export async function guess(parts, sizesOf) {
  const seconds = (all) => all.reduce((sum, it) => sum + it.seconds, 0);
  const bytes = (all) => all.reduce((sum, it) => sum + it.bytes, 0);
  if (parts.length && parts.every((it) => it.bytes)) return bytes(parts);
  const count = Math.min(ASKED, parts.length);
  const some = Array.from({ length: count }, (_, at) => parts[Math.floor(((at + 0.5) * parts.length) / count)]);
  const sizes = await sizesOf(some.map((it) => it.url));
  const known = some.map((it, at) => ({ seconds: it.seconds, bytes: sizes[at] })).filter((it) => it.bytes && it.seconds);
  return known.length * 2 > count ? (bytes(known) / seconds(known)) * seconds(parts) : 0;
}

const asking = new Set();

/** Asks for the sizes of all videos of `tab` that weren't asked for yet. They are kept with their lists. */
export async function measure(tab) {
  const items = Object.values((await look(tab)).items);
  const open = items.filter((it) => it.list?.isMain && it.from && !it.isMeasured && !it.list.isProtected && !it.list.isLive);
  await Promise.all(open.map((item) => measureOne(tab, item)));
}

async function measureOne(tab, { from, frame, list }) {
  const own = `${tab} ${from}`;
  if (asking.has(own)) return;
  asking.add(own);
  try {
    const known = new Map();
    const once = (url, how) => known.get(url) ?? known.set(url, how()).get(url);
    const file = (url) => once(url, async () => (await lengths(tab, frame, [url]))[0]);
    const parts = (url) =>
      once(url, async () => {
        const text = await textOf(tab, frame, url);
        // One without an end goes on growing.
        return text?.includes("#EXT-X-ENDLIST") ? guess(pieces(text, url), (urls) => lengths(tab, frame, urls)) : 0;
      });
    const sizes = [];
    await Promise.all(
      chosen(list).map(async ({ quality, sounds }) => {
        // The sound may be in files of its own.
        const [urls, how] = quality.files ? [quality.files, file] : [[quality.url, sounds[0]?.url].filter(Boolean), parts];
        if (urls.includes(from)) return;
        const all = await Promise.all(urls.map(how));
        if (all.every(Boolean)) sizes[list.qualities.indexOf(quality)] = all.reduce((a, b) => a + b, 0);
      }),
    );
    await keepSizes(tab, from, sizes);
  } finally {
    asking.delete(own);
  }
}
