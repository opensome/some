/** A length such as 1:02:03. */
export function length(seconds) {
  const [h, m, s] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, Math.floor(seconds) % 60];
  const two = (number) => String(number).padStart(2, "0");
  return h ? `${h}:${two(m)}:${two(s)}` : `${m}:${two(s)}`;
}

export function size(bytes, language) {
  const [amount, unit] = bytes >= 1e9 ? [bytes / 1e9, "GB"] : [bytes / 1e6, "MB"];
  return `${amount.toLocaleString(language, { maximumFractionDigits: amount < 10 ? 1 : 0 })} ${unit}`;
}

/** What there is to know of an entry before it is downloaded: how sharp and long, or of what kind and how large. */
export function about(entry, text, language) {
  if (entry.isLive) return text("live");
  const kind = entry.isSound ? text("sound") : text("video");
  // Several stand below it.
  const sharp = entry.qualities.length === 1 ? `${entry.qualities[0].lines}p` : entry.ending || kind;
  const much = entry.seconds ? length(entry.seconds) : entry.size ? size(entry.size, language) : "";
  return [sharp, much].filter(Boolean).join(" · ");
}
