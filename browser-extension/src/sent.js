// What the browser said when it asked for an address. Some has to say the same, or the server refuses it.

const WANTED = ["accept-language", "authorization", "cookie", "origin", "referer", "user-agent"];
const MOST = 500;

const kept = new Map();

function onSent({ url, method, requestHeaders }) {
  const headers = {};
  for (const { name, value } of requestHeaders ?? []) {
    if (value && WANTED.includes(name.toLowerCase())) headers[name.toLowerCase()] = value;
  }
  kept.delete(url);
  kept.set(url, { method, headers });
  if (kept.size > MOST) kept.delete(kept.keys().next().value);
}

/** Listens, or no longer does and forgets what it heard. */
export function hear(on) {
  chrome.webRequest.onSendHeaders.removeListener(onSent);
  if (!on) return kept.clear();
  chrome.webRequest.onSendHeaders.addListener(
    onSent,
    { urls: ["http://*/*", "https://*/*"], types: ["main_frame", "sub_frame", "xmlhttprequest", "media", "object", "other"] },
    ["requestHeaders", "extraHeaders"],
  );
}

/** How `url` was asked for lately, as `{ method, headers }`. */
export const sent = (url) => kept.get(url);

/** The cookies the browser would send to each of `urls`, as Some fetches what is at other hosts, too. */
export async function cookies(urls, page) {
  const each = [...new Set(urls.map((url) => new URL(url).origin))].slice(0, 12).map(async (origin) => {
    const own = await chrome.cookies.getAll({ url: `${origin}/` });
    // Those a site has only within another, which that one's address opens.
    let within = [];
    try {
      within = await chrome.cookies.getAll({ url: `${origin}/`, partitionKey: { topLevelSite: new URL(page).origin } });
    } catch {
      // Older browsers have none.
    }
    const all = new Map([...own, ...within].map(({ name, value }) => [name, value]));
    return { host: new URL(origin).host, value: [...all].map(([name, value]) => `${name}=${value}`).join("; ") };
  });
  return (await Promise.all(each)).filter(({ value }) => value);
}
