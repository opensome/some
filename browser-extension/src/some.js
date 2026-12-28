// The way to the app, which the browser starts a part of for each message.

const HOST = "dev.some.downloader";

/** Asks Some for something. It says `{ ok: true }`, or `{ ok: false, why }`. */
export async function ask(message) {
  try {
    const answer = await chrome.runtime.sendNativeMessage(HOST, { version: 1, ...message });
    return answer?.ok ? answer : { ok: false, why: answer?.why ?? "refused" };
  } catch (error) {
    // Some isn't installed, or its downloader was never opened.
    console.warn("Some can't be reached:", error.message);
    return { ok: false, why: "missing" };
  }
}
