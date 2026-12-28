// Reads HLS lists as far as the popup says something of them. Some reads them again to save them.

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
  let [seconds, ends, isProtected, parts] = [0, false, false, 0];
  const hosts = new Set();
  let next;
  for (const line of lines) {
    if (line.startsWith("#EXT-X-STREAM-INF:")) {
      const { RESOLUTION = "", BANDWIDTH } = attributes(line.slice(18));
      const [width, height] = RESOLUTION.split("x").map(Number);
      next = { width: width || 0, height: height || 0, bits: Number(BANDWIDTH) || 0 };
    } else if (line.startsWith("#EXT-X-MEDIA:") || line.startsWith("#EXT-X-I-FRAME-STREAM-INF:")) {
      const { URI } = attributes(line.slice(line.indexOf(":") + 1));
      if (URI) others.push(whole(URI));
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
  if (qualities.length) return { ...common, isMain: true, qualities, others: others.filter(Boolean) };
  return { ...common, isMain: false, seconds, isLive: !ends, parts };
}

/** What a picture this large is called by: its lines, as if it filled 16:9. */
export function lines({ width, height }) {
  const [shorter, longer] = [Math.min(width, height), Math.max(width, height)];
  return Math.max(shorter, Math.floor((longer * 9 + 7) / 16));
}
