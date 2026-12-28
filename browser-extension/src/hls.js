// Reads the lists of videos, those of HLS here, as far as the popup says something of them. Some reads them again to save them.

import * as dash from "./dash.js";

const DRM = /urn:uuid:|com\.apple\.streamingkeydelivery|com\.microsoft\.playready|com\.widevine/i;

/** The attributes of a line, such as `BANDWIDTH=1000,CODECS="avc1,mp4a"`. */
export function attributes(line) {
  const found = {};
  for (const [, name, quoted, plain] of line.matchAll(/([A-Z0-9-]+)=(?:"([^"]*)"|([^,]*))/g)) {
    found[name] = quoted ?? plain;
  }
  return found;
}

const isList = (text) => text.trimStart().startsWith("#EXTM3U");

/** What the list `text` says, whose addresses start from its own, `base`; or nothing if it is none. */
export function read(text, base) {
  if (dash.isDash(text)) return dash.read(text, base);
  if (!isList(text)) return undefined;
  const whole = (url) => {
    try {
      return new URL(url, base).href;
    } catch {
      return undefined;
    }
  };
  const lines = text.split(/\r?\n/).map((line) => line.trim());
  const qualities = [];
  const others = [];
  const sounds = [];
  let [seconds, ends, isProtected, parts] = [0, false, false, 0];
  const hosts = new Set();
  let next;
  for (const line of lines) {
    if (line.startsWith("#EXT-X-STREAM-INF:")) {
      const { RESOLUTION = "", BANDWIDTH, "AVERAGE-BANDWIDTH": AVERAGE, "FRAME-RATE": RATE, CODECS = "", AUDIO } = attributes(line.slice(18));
      const [width, height] = RESOLUTION.split("x").map(Number);
      next = { width: width || 0, height: height || 0, bits: Number(AVERAGE ?? BANDWIDTH) || 0, isUsual: Boolean(AVERAGE), rate: Math.round(Number(RATE)) || 0, codecs: CODECS, group: AUDIO };
    } else if (line.startsWith("#EXT-X-MEDIA:") || line.startsWith("#EXT-X-I-FRAME-STREAM-INF:")) {
      const { URI, TYPE, NAME = "", DEFAULT, "GROUP-ID": group } = attributes(line.slice(line.indexOf(":") + 1));
      if (URI) others.push(whole(URI));
      // One without an address is in the pictures' parts.
      if (URI && TYPE === "AUDIO") sounds.push({ group, name: NAME, url: whole(URI), isFirst: DEFAULT === "YES" });
    } else if (line.startsWith("#EXT-X-KEY:") || line.startsWith("#EXT-X-SESSION-KEY:")) {
      const { METHOD = "", KEYFORMAT = "" } = attributes(line.slice(line.indexOf(":") + 1));
      isProtected ||= METHOD.startsWith("SAMPLE-AES") || DRM.test(KEYFORMAT);
    } else if (line.startsWith("#EXTINF:")) {
      seconds += parseFloat(line.slice(8)) || 0;
    } else if (line.startsWith("#EXT-X-ENDLIST")) {
      ends = true;
    } else if (line && !line.startsWith("#")) {
      const url = whole(line);
      if (!url) continue;
      hosts.add(new URL(url).origin);
      if (next) qualities.push({ ...next, url });
      else parts += 1;
      next = undefined;
    }
  }
  const common = { hosts: [...hosts], isProtected };
  if (qualities.length) return { ...common, isMain: true, qualities, sounds, others: others.filter(Boolean) };
  return { ...common, isMain: false, seconds, isLive: !ends, parts };
}

/** The qualities of a main list to pick from, the best first: each once, as Some takes it, with its own sounds. */
export function chosen({ qualities, sounds }) {
  const isCommon = ({ codecs }) => !codecs || (codecs.includes("avc1") && codecs.includes("mp4a"));
  const side = (it) => Math.min(it.width, it.height);
  const order = (a, b) => side(b) - side(a) || Math.floor(b.rate / 40) - Math.floor(a.rate / 40) || isCommon(b) - isCommon(a) || b.bits - a.bits;
  const found = new Map();
  for (const quality of qualities.filter((it) => it.height).sort(order)) {
    if (found.has(lines(quality))) continue;
    const own = sounds.filter((it) => it.group === quality.group).sort((a, b) => b.isFirst - a.isFirst);
    found.set(lines(quality), { quality, sounds: own });
  }
  return [...found.values()];
}

/**
 * What the popup shows of them: the size, if it was asked for, or else the bits a second if they are the
 * usual ones and not the most, and the names of the sounds if there are several.
 */
export const picks = (list) =>
  chosen(list).map(({ quality, sounds }) => ({
    lines: lines(quality),
    size: quality.size,
    bits: quality.isUsual ? quality.bits : undefined,
    sounds: sounds.length > 1 ? sounds.map((it) => it.name) : [],
  }));

/** The parts that the list `text` names, each with its seconds, and its bytes if the list says them. */
export function pieces(text, base) {
  const found = [];
  let [seconds, bytes] = [0, undefined];
  for (const line of text.split(/\r?\n/).map((it) => it.trim())) {
    if (line.startsWith("#EXTINF:")) seconds = parseFloat(line.slice(8)) || 0;
    else if (line.startsWith("#EXT-X-BYTERANGE:")) bytes = parseInt(line.slice(17), 10) || undefined;
    else if (line && !line.startsWith("#")) {
      if (URL.canParse(line, base)) found.push({ url: new URL(line, base).href, seconds, bytes });
      [seconds, bytes] = [0, undefined];
    }
  }
  return found;
}

/** What a picture this large is called by: its lines, as if it filled 16:9. */
export function lines({ width, height }) {
  const [shorter, longer] = [Math.min(width, height), Math.max(width, height)];
  return Math.max(shorter, Math.floor((longer * 9 + 7) / 16));
}
