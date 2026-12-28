// Stands between the page and the extension.
(() => {
  const pass = (message) => {
    try {
      chrome.runtime.sendMessage(message).catch(() => {});
    } catch {
      // The extension was updated while the page was open.
    }
  };

  if (window === window.top) pass({ is: "page" });

  window.addEventListener("message", ({ source, data }) => {
    const found = source === window && data?.someList;
    if (typeof found?.url === "string" && typeof found.list === "string") pass({ is: "list", ...found });
  });

  // Fired where a video needs a key that only the browser may have.
  document.addEventListener("encrypted", () => pass({ is: "drm" }), true);

  if (window === window.top) {
    chrome.runtime.onMessage.addListener((message, _, answer) => {
      if (message?.ask !== "site") return;
      answer(document.querySelector('meta[property="og:site_name"]')?.content ?? "");
    });
  }
})();
