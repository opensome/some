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

  // What the browser's menu is about to open for
  document.addEventListener(
    "mousedown",
    (event) => {
      if (event.button !== 2) return;
      const link = event.composedPath().find((it) => it.href);
      pass({ is: "menu", url: String(link?.href ?? "") });
    },
    true,
  );

  if (window === window.top) {
    chrome.runtime.onMessage.addListener((message, _, answer) => {
      if (message?.ask !== "site") return;
      answer(document.querySelector('meta[property="og:site_name"]')?.content ?? "");
    });
  }
})();
