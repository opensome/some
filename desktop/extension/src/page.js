// Runs as part of the page. It hands on the HLS lists the page fetches, as they came: some sites give them
// another name, and some answer only once.
(() => {
  const START = "#EXTM3U";
  const LARGEST = 4 << 20;
  const text = new TextDecoder();

  const tell = (url, list) => {
    if (list.length <= LARGEST) window.postMessage({ someList: { url, list } }, "*");
  };
  const starts = (bytes) => text.decode(bytes.slice(0, 32)).trimStart().startsWith(START);

  const { fetch } = window;
  window.fetch = function (...given) {
    const answer = fetch.apply(this, given);
    answer.then(look).catch(() => {});
    return answer;
  };

  async function look(answer) {
    const type = answer.headers.get("content-type") ?? "";
    if (!answer.ok || !answer.body || /^(video|audio|image|font)\//.test(type) || /css|javascript|wasm/.test(type)) return;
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
          if (response.slice(0, 32).trimStart().startsWith(START)) tell(this.responseURL, response);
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
