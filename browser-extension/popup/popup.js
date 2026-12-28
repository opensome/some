import { isOn } from "../src/take.js";
import { ICONS, SHAPES } from "./drawn.js";
import { about } from "./words.js";

const text = (name) => chrome.i18n.getMessage(name);
const ask = (message) => chrome.runtime.sendMessage(message);
/** How long the popup says what became of a download that Some took. */
const LATELY = 15_000;
/** How long a button says that it copied something. */
const COPIED = 2000;

function make(tag, { is = "", text = "", ...more } = {}, ...children) {
  const made = Object.assign(document.createElement(tag), more);
  if (is) made.className = is;
  if (text) made.textContent = text;
  made.append(...children.filter(Boolean));
  return made;
}

function drawn(path, size, units, name = "") {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", `0 0 ${units} ${units}`);
  svg.setAttribute("aria-hidden", "true");
  if (size) [svg.style.width, svg.style.height] = [`${size}px`, `${size}px`];
  if (name) svg.setAttribute("class", name);
  const line = document.createElementNS("http://www.w3.org/2000/svg", "path");
  line.setAttribute("d", path);
  svg.append(line);
  return svg;
}
const icon = (name, size = 24) => drawn(ICONS[name], size, 24);

function shape(form, symbol, side, isAccent = false) {
  const made = make("span", { is: isAccent ? "shape accent" : "shape" }, drawn(SHAPES[form], 0, 48, "form"), icon(symbol, side * 0.46));
  made.style.setProperty("--side", `${side}px`);
  return made;
}

/** A card that says how it is, where there is no list. */
const place = (form, symbol, name) =>
  make("section", { is: "place" }, shape(form, symbol, 96, true), make("div", { is: "words" }, make("span", { is: "title", text: text(name) }), make("span", { is: "below", text: text(`${name}_message`) })));

const words = (title, below) => make("span", { is: "words" }, make("span", { is: "title", text: title, title }), below);

function copyButton(entry) {
  const made = make("button", { is: "icon", title: text("copy"), ariaLabel: `${text("copy")}: ${entry.name}` }, icon("content_copy", 20));
  let ends;
  made.onclick = async () => {
    await navigator.clipboard.writeText(entry.url);
    made.classList.add("copied");
    made.replaceChildren(icon("check", 20));
    made.title = text("copied");
    clearTimeout(ends);
    ends = setTimeout(() => {
      made.classList.remove("copied");
      made.replaceChildren(icon("content_copy", 20));
      made.title = text("copy");
    }, COPIED);
  };
  return made;
}

function saveButton(tab, entry, below) {
  const made = make("button", { is: "icon", title: text("download"), ariaLabel: `${text("download")}: ${entry.name}` }, icon("download", 20));
  const says = below.textContent;
  made.onclick = async () => {
    made.disabled = true;
    made.classList.add("waits");
    made.replaceChildren(drawn(SHAPES.soft, 20, 48));
    const { ok, why } = await ask({ ask: "save", tab, id: entry.id });
    made.classList.remove("waits");
    if (ok) {
      made.classList.add("done");
      made.replaceChildren(icon("check", 20));
      made.title = text("sent");
      return;
    }
    made.disabled = false;
    made.replaceChildren(icon("download", 20));
    if (why === "missing") return show(place("ghost", "link_off", "missing"));
    below.textContent = text("failed");
    below.classList.add("failed");
    setTimeout(() => {
      below.textContent = says;
      below.classList.remove("failed");
    }, 4000);
  };
  return made;
}

function row(tab, entry) {
  const symbol = entry.isLive ? "live_tv" : entry.isSound ? "music_note" : "movie";
  const below = make("span", { is: "below", text: about(entry, text, chrome.i18n.getUILanguage()) });
  return make("div", { is: "row" }, shape("cookie", symbol, 48), words(entry.name, below), make("div", { is: "buttons" }, copyButton(entry), !entry.isLive && saveButton(tab, entry, below)));
}

const show = (...content) => document.getElementById("content").replaceChildren(...content);

/** Says that Some has the download that was just begun, which the browser no longer shows. */
function showTaken(taken) {
  const back = make("button", { is: "text", text: text("back") });
  back.onclick = async () => {
    await ask({ ask: "back", taken });
    window.close();
  };
  const open = make("button", { is: "tonal", text: text("open") });
  open.onclick = async () => {
    await ask({ ask: "open" });
    window.close();
  };
  show(
    make("h1", { text: text("taken") }),
    make("div", { is: "list" }, make("div", { is: "row" }, shape("cookie", "description", 48), words(taken.name))),
    make("div", { is: "ends" }, back, open),
  );
}

async function showFound(tab) {
  const { isYouTube, isProtected, entries = [] } = await ask({ ask: "found", tab });
  if (isYouTube) return show(place("cookie", "movie", "youtube"));
  if (entries.length) {
    return show(make("h1", { text: text("found") }), make("div", { is: "list" }, ...entries.map((entry) => row(tab, entry))));
  }
  show(isProtected ? place("burst", "lock", "protected") : place("cookie", "search", "none"));
}

for (const it of document.querySelectorAll("[data-text]")) it.textContent = text(it.dataset.text);
document.documentElement.lang = chrome.i18n.getUILanguage();
document.title = text("name");

const takes = document.getElementById("takes");
takes.checked = await isOn();
takes.onchange = () => chrome.storage.local.set({ takes: takes.checked });

// Tests open this page in a tab, where it has to be told which one is meant.
const given = Number(new URLSearchParams(location.search).get("tab"));
const tab = given || (await chrome.tabs.query({ active: true, currentWindow: true }))[0]?.id;
const { taken } = await chrome.storage.session.get("taken");
if (taken && Date.now() - taken.at < LATELY) {
  showTaken(taken);
} else {
  await showFound(tab);
  // What is found while it is open joins the list, unless something in it was pressed already.
  chrome.storage.session.onChanged.addListener((changes) => {
    if (changes[`tab:${tab}`] && !document.querySelector(".waits, .done, .failed")) void showFound(tab);
  });
  void ask({ ask: "hello" }).then(({ why }) => {
    if (why === "missing") show(place("ghost", "link_off", "missing"));
  });
}
