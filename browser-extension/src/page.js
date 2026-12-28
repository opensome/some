// Runs as part of the page. It hands on the lists of videos the page fetches, as they came: some sites give them
// another name, and some answer only once.
(() => {
  // HLS, and DASH after the first line of an XML file
  const START = /^\s*(#EXTM3U|<[^]*<MPD|<MPD)/;
  const LARGEST = 4 << 20;
  const text = new TextDecoder();

  const told = new Set();
  const tell = (url, list) => {
    if (list.length > LARGEST) return;
    window.postMessage({ someList: { url, list } }, "*");
    if (!url.startsWith("blob:")) return;
    told.add(url);
    if (list.includes("#EXT-X-STREAM-INF:")) list.match(/blob:[^\s"]+/g)?.forEach(open);
  };
  const starts = (bytes) => START.test(text.decode(bytes.slice(0, 1024)));

  const { fetch } = window;

  /** Reads a list that the page has made itself, before its player does: only the page can open it. */
  async function open(url) {
    if (told.has(url)) return;
    told.add(url);
    try {
      const list = await (await fetch(url)).text();
      if (START.test(list.slice(0, 1024))) tell(url, list);
    } catch {
      // The page has let go of it.
    }
  }

  window.fetch = function (...given) {
    const answer = fetch.apply(this, given);
    answer.then(look).catch(() => {});
    return answer;
  };

  async function look(answer) {
    const type = answer.headers.get("content-type") ?? "";
    if (!answer.ok || !answer.body || (/^(video|audio|image|font)\//.test(type) && !/mpegurl/i.test(type)) || /css|javascript|wasm/.test(type)) return;
    if (Number(answer.headers.get("content-length")) > LARGEST) return;
    const reader = answer.clone().body.getReader();
    const parts = [];
    let size = 0;
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      parts.push(value);
      size += value.length;
      if ((parts.length === 1 && !starts(value)) || size > LARGEST) return void reader.cancel();
    }
    if (parts.length) tell(answer.url, await new Blob(parts).text());
  }

  const { send } = XMLHttpRequest.prototype;
  XMLHttpRequest.prototype.send = function (...given) {
    this.addEventListener("load", () => {
      try {
        const { responseType: type, response } = this;
        if (type === "" || type === "text") {
          if (START.test(response.slice(0, 1024))) tell(this.responseURL, response);
        } else if (type === "arraybuffer" && response && starts(response)) {
          tell(this.responseURL, text.decode(response));
        }
      } catch {
        // The page's own business
      }
    });
    return send.apply(this, given);
  };
})();
