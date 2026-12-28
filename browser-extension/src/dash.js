// Reads DASH lists as far as the popup says something of them. Some reads them again to save them. There is
// no DOMParser where the extension listens.

const TAGS = /<(\/?)([\w:.-]+)((?:[^>"']|"[^"]*"|'[^']*')*?)(\/?)>([^<]*)/g;
const MARKS = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" };

const plain = (text) => text.replace(/&(?:#(x?)([0-9a-f]+)|(\w+));/gi, (all, hex, code, name) => (code ? String.fromCodePoint(parseInt(code, hex ? 16 : 10)) : (MARKS[name] ?? all)));

/** The tags of `text` in one another, each with its attributes and what it says. */
function tree(text) {
  const root = { inside: [] };
  const around = [root];
  for (const [, ends, name, line, isEmpty, says] of text.replace(/<!--[\s\S]*?-->/g, "").matchAll(TAGS)) {
    if (ends) {
      if (around.length > 1) around.pop();
      continue;
    }
    const attributes = {};
    for (const [, key, one, other] of line.matchAll(/([\w:.-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')/g)) attributes[key] = plain(one ?? other);
    const tag = { name: name.split(":").pop(), attributes, says: plain(says.trim()), inside: [] };
    around.at(-1).inside.push(tag);
    if (!isEmpty) around.push(tag);
  }
  return root;
}

const of = (tag, name) => tag.inside.filter((it) => it.name === name);
const has = (tag, name) => tag.inside.some((it) => it.name === name || has(it, name));

/** The seconds of a duration such as `PT1H2M3.5S`. */
function seconds(text = "") {
  const [, days, hours, minutes, rest] = text.match(/^P(?:([\d.]+)D)?(?:T(?:([\d.]+)H)?(?:([\d.]+)M)?(?:([\d.]+)S)?)?$/) ?? [];
  return (Number(days) || 0) * 86400 + (Number(hours) || 0) * 3600 + (Number(minutes) || 0) * 60 + (Number(rest) || 0);
}

function rate(text = "") {
  const [over, under] = text.split("/").map(Number);
  return Math.round(over / (under || 1)) || 0;
}

/** Whether `text`, or the start of one, is a list. */
export const isDash = (text) => text.trimStart().startsWith("<") && text.includes("<MPD");

/**
 * What the list `text` says, whose addresses start from its own, `base`, in the same words as one of HLS.
 * What comes as one file has its address in `files`, with that of its sound.
 */
export function read(text, base) {
  const [list] = of(tree(text), "MPD");
  const [period, ...more] = list ? of(list, "Period") : [];
  if (!period) return undefined;
  const hosts = new Set();
  const inner = (tag, from) => {
    try {
      return new URL(of(tag, "BaseURL")[0]?.says ?? "", from).href;
    } catch {
      return from;
    }
  };
  const start = inner(period, inner(list, base));
  const sets = [];
  for (const set of of(period, "AdaptationSet")) {
    const from = inner(set, start);
    const tracks = of(set, "Representation").map((track) => {
      const it = { ...set.attributes, ...track.attributes };
      const url = inner(track, from);
      hosts.add(new URL(url).origin);
      const isFile = has(track, "SegmentBase") || of(set, "SegmentBase").length > 0;
      return { width: Number(it.width) || 0, height: Number(it.height) || 0, bits: Number(it.bandwidth) || 0, rate: rate(it.frameRate), codecs: it.codecs ?? "", kind: it.mimeType ?? it.contentType ?? "", file: isFile && !more.length ? url : undefined };
    });
    const [first] = tracks;
    const isTrick = of(set, "EssentialProperty").some((it) => it.attributes.schemeIdUri?.includes("trickmode"));
    if (!first || first.kind.includes("webm") || isTrick) continue;
    const isSound = first.kind.startsWith("audio");
    if (!isSound && !first.kind.startsWith("video") && !first.width) continue;
    const name = of(set, "Label")[0]?.says || set.attributes.label || set.attributes.lang || "";
    sets.push({ isSound, name, isFirst: of(set, "Role").some((it) => it.attributes.value === "main"), tracks });
  }
  const best = ({ tracks }) => tracks.reduce((a, b) => (b.bits >= a.bits ? b : a));
  const heard = sets.filter((it) => it.isSound);
  const isCommon = (set) => best(set).codecs.startsWith("mp4a");
  heard.sort((a, b) => b.isFirst - a.isFirst || isCommon(b) - isCommon(a));
  const sounds = heard.filter((set, at) => heard.findIndex((it) => it.name === set.name) === at);
  const sound = sounds[0] && best(sounds[0]);
  const qualities = sets
    .filter((it) => !it.isSound)
    .flatMap((it) => it.tracks)
    .map(({ kind, file, ...it }) => ({
      ...it,
      url: base,
      bits: it.bits + (sound?.bits ?? 0),
      codecs: [it.codecs, sound?.codecs].filter(Boolean).join(),
      files: file && (!sound || sound.file) ? [file, sound?.file].filter(Boolean) : undefined,
    }));
  return {
    hosts: [...hosts],
    isProtected: has(list, "ContentProtection"),
    isMain: true,
    isLive: list.attributes.type === "dynamic",
    seconds: seconds(list.attributes.mediaPresentationDuration) || [period, ...more].reduce((all, it) => all + seconds(it.attributes.duration), 0),
    qualities,
    sounds: sounds.map(({ name, isFirst }) => ({ name, isFirst })),
    others: [],
  };
}
