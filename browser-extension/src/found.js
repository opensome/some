// Makes a short list of names out of the many addresses a page loads.

import { picks } from "./hls.js";

/** Smaller files are previews, the sounds of buttons, and pieces of streams. */
const SMALLEST = 1 << 20;
/** What a player is given as its file is seldom a piece, so it may be smaller. */
const SMALLEST_PLAYED = 200 << 10;

const PIECES = /\.(ts|m4s|m4f|cmf[vat]|aac|vtt|srt|key|jpe?g|png|gif|webp)$/i;
const MEDIA = /\.(mp4|m4v|webm|mkv|mov|avi|flv|m4a|mp3|ogg|opus|flac|wav)$/i;
const LIST = /\.(m3u8?|mpd)$/i;
const SOUND = /\.(m4a|mp3|ogg|opus|flac|wav)$/i;

/** What an answer of the network is: a "stream", a "file", or nothing of interest. */
export function kindOf({ url, type = "", size = 0, isPlayed = false }) {
  const path = new URL(url).pathname;
  type = type.toLowerCase();
  if (/mpegurl|dash\+xml/.test(type) || LIST.test(path)) return "stream";
  if (PIECES.test(path) || type.includes("mp2t")) return undefined;
  if (!/^(video|audio)\//.test(type) && !MEDIA.test(path)) return undefined;
  return size && size < (isPlayed ? SMALLEST_PLAYED : SMALLEST) ? undefined : "file";
}

/** An address without what changes from one request to the next. */
export const place = (url) => {
  const { origin, pathname } = new URL(url);
  return origin + pathname;
};

/** Whether an address says itself that it is one of a list, so that no other video has the same. */
export const isNamed = (url) => LIST.test(new URL(url).pathname);

/**
 * What an item is known by. Some servers have everything at one place and tell it apart by the query, whose
 * parts change, too. There a played file is known by its size, and none takes the place of a list.
 */
export function spot({ kind, url, isPlayed, size }) {
  const at = place(url);
  return kind === "stream" || MEDIA.test(new URL(url).pathname) ? at : `${at} ${isPlayed ? size : ""}`;
}

const GENERIC = /^(video|movie|film|media|file|index|master|main|play(list|er)?|stream|source|output|original|download|get|hls|sd|hd|fhd|\d+p?)$/i;

/** The name of the file at `url`, if somebody would know it by that. */
export function nameIn(url) {
  let name = new URL(url).pathname.split("/").pop();
  try {
    name = decodeURIComponent(name);
  } catch {
    // It stays as it is.
  }
  name = name.replace(/\.[a-z0-9]{2,5}$/i, "").trim();
  // Numbers and letters that a machine has thrown together name nothing.
  const isMade = /^[0-9a-f-]{12,}$/i.test(name) || (/^\S{16,}$/.test(name) && /\d.*[a-z].*\d/i.test(name) && !/[-_. ]/.test(name));
  return !name || isMade || GENERIC.test(name) || !/\p{L}{2}/u.test(name) ? undefined : name;
}

const letters = (text) => text.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");

/** The title of a page without the name of its site, which most have at one end. */
export function titleOf(title = "", url = "", site = "") {
  let host = "";
  try {
    host = new URL(url).hostname.replace(/^www\./, "");
  } catch {
    // A page without an address has no site.
  }
  const names = [site, host, host.split(".").slice(0, -1).join("."), host.split(".").at(-2) ?? ""];
  const sites = new Set(names.map(letters).filter(Boolean));
  const parts = title.replace(/^\(\d+\)\s*/, "").split(/(\s+[|\-–—•·:»]\s+)/);
  while (parts.length > 2 && sites.has(letters(parts.at(-1)))) parts.splice(-2);
  while (parts.length > 2 && sites.has(letters(parts[0]))) parts.splice(0, 2);
  return parts.join("").replace(/\s+/g, " ").trim() || host;
}

/**
 * What to show of all that a tab has loaded, `kept`: one entry for each video, the longest first, with
 * its qualities together.
 */
export function shown(kept, page = {}) {
  const items = Object.values(kept?.items ?? {});
  if (kept?.drm) return { isProtected: true, entries: [] };
  // A site can go to another video without loading its page anew.
  const path = page.url && place(page.url);
  const here = items.filter((item) => item.path === path);
  const current = here.length ? here : items;

  const streams = current.filter((item) => item.kind === "stream");
  const byPlace = new Map(streams.map((item) => [place(item.url), item]));
  const inside = new Set();
  for (const { list } of streams) {
    if (list?.isMain) for (const url of [...list.qualities.map((it) => it.url), ...list.others]) inside.add(place(url));
  }
  const outer = streams.filter((item) => item.list?.isMain || !inside.has(place(item.url)));
  const title = titleOf(page.title, page.url, page.site);

  const entries = outer.map((item) => {
    const own = item.list?.isMain ? item.list.qualities.map((it) => byPlace.get(place(it.url))?.list).filter(Boolean) : [item.list].filter(Boolean);
    const seconds = Math.max(0, ...own.map((list) => list.seconds ?? 0));
    const all = item.list?.isMain ? picks(item.list) : [];
    return {
      id: item.id,
      kind: "stream",
      url: item.url,
      name: title,
      qualities: all.map(({ lines, bits, size, sounds }) => ({ lines, size: size ?? (bits ? (bits / 8) * seconds : undefined), sounds })),
      seconds,
      isLive: own.some((list) => list.isLive),
      isProtected: Boolean(item.list?.isProtected || own.some((list) => list.isProtected)),
    };
  });
  const open = entries.filter((entry) => !entry.isProtected);
  open.sort((a, b) => b.seconds - a.seconds);

  // Beside a stream, a file that no player was given is a piece of it.
  const hasStreams = streams.length > 0;
  const files = current.filter((item) => item.kind === "file" && (item.isPlayed || !hasStreams));
  files.sort((a, b) => b.size - a.size);
  // A page with one video is about that. Of several, each goes by its own name if it has one.
  const hasOthers = open.length + files.length > 1;
  for (const item of files) {
    const name = nameIn(item.url);
    const ending = new URL(item.url).pathname.match(MEDIA)?.[1];
    open.push({
      id: item.id,
      kind: "file",
      url: item.url,
      name: (hasOthers && name) || title || name,
      size: item.size,
      ending: (ending ?? item.type.split(/[/;]/)[1] ?? "").toUpperCase().slice(0, 5),
      isSound: item.type.startsWith("audio/") || SOUND.test(new URL(item.url).pathname),
      qualities: [],
      seconds: 0,
      isLive: false,
    });
  }
  return { isProtected: !open.length && entries.length > 0, entries: open };
}
