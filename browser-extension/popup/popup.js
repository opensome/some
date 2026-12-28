import { isOn } from "../src/on.js";
import { ICONS, SHAPES } from "./drawn.js";
import { about, size } from "./words.js";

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

/** The entry whose qualities are shown, by its ID, or null if the user closed them. */
let opened;

/** What was picked of the sounds of each entry, by its ID. */
const heard = new Map();

/** Has Some download `entry` in the quality of `lines`, or the best one. What went wrong stands in `below`. */
function saveButton(tab, entry, below, lines = 0) {
  const what = lines ? `${entry.name}, ${lines}p` : entry.name;
  const made = make("button", { is: "icon", title: text("download"), ariaLabel: `${text("download")}: ${what}` }, icon("download", 20));
  const says = below.textContent;
  made.onclick = async () => {
    made.disabled = true;
    made.classList.add("waits");
    made.replaceChildren(drawn(SHAPES.soft, 20, 48));
    const { ok, why } = await ask({ ask: "save", tab, id: entry.id, pick: { lines, sound: heard.get(entry.id) } });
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

/** Picks the sound of a video that has several, such as in more than one language. */
function soundPicker(entry, sounds) {
  if (!sounds.includes(heard.get(entry.id))) heard.set(entry.id, sounds[0]);
  const each = sounds.map((name) => {
    const made = make("button", { is: "choice", text: name, role: "radio", ariaChecked: String(heard.get(entry.id) === name) });
    made.onclick = () => {
      heard.set(entry.id, name);
      for (const it of each) it.ariaChecked = String(it === made);
    };
    return made;
  });
  return make("div", { is: "row choices", role: "radiogroup", ariaLabel: text("sound") }, ...each);
}

function qualityRow(tab, entry, { lines, size: bytes }) {
  const below = make("span", { is: "below", text: bytes ? size(bytes, chrome.i18n.getUILanguage()) : "" });
  return make("div", { is: "row" }, make("span", { is: "title", text: `${lines}p` }), below, saveButton(tab, entry, below, lines));
}

/** Shows the qualities of the entry that was pressed and hides those of any other, or hides its own. */
function toggle(id) {
  opened = opened === id ? null : id;
  for (const under of document.querySelectorAll(".under")) {
    const isOpened = under.dataset.of === opened;
    under.classList.toggle("opened", isOpened);
    under.previousElementSibling.querySelector("[aria-expanded]").ariaExpanded = String(isOpened);
    if (isOpened) under.ontransitionend = () => under.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }
}

/** The rows of an entry: its own, and what there is to pick from, which that one opens. */
function rows(tab, entry) {
  const { id, qualities, isLive } = entry;
  const sounds = qualities[0]?.sounds ?? [];
  if (isLive || (qualities.length < 2 && !sounds.length)) return [row(tab, entry, !isLive && saveButton)];
  const more = () => {
    const made = make("button", { is: "icon", title: text("qualities"), ariaLabel: `${text("qualities")}: ${entry.name}`, ariaExpanded: String(opened === id) }, icon("expand_more", 20));
    made.onclick = () => toggle(id);
    return made;
  };
  const each = qualities.map((quality) => qualityRow(tab, entry, quality));
  const under = make("div", { is: opened === id ? "under opened" : "under" }, make("div", {}, sounds.length > 0 && soundPicker(entry, sounds), ...each));
  under.dataset.of = id;
  return [row(tab, entry, more), under];
}

/** The row of an entry, with the button that `last` makes at its end. */
function row(tab, entry, last) {
  const symbol = entry.isLive ? "live_tv" : entry.isSound ? "music_note" : "movie";
  const below = make("span", { is: "below", text: about(entry, text, chrome.i18n.getUILanguage()) });
  return make("div", { is: "row" }, shape("cookie", symbol, 48), words(entry.name, below), make("div", { is: "buttons" }, // What only the page has can't be opened anywhere else.
    !entry.url.startsWith("blob:") && copyButton(entry), last && last(tab, entry, below)));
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
  const { isOff, isOlder, isYouTube, isProtected, entries = [] } = await ask({ ask: "found", tab });
  if (isOff) return show(place("cookie", "search_off", "off"));
  if (isYouTube) return show(place("cookie", "movie", "youtube"));
  if (entries.length) {
    // Where there is nothing else, nothing has to be opened first.
    if (opened === undefined && entries.length === 1) opened = entries[0].id;
    return show(make("h1", { text: text("found") }), make("div", { is: "list" }, ...entries.flatMap((entry) => rows(tab, entry))));
  }
  if (isOlder && !isProtected) return show(place("cookie", "refresh", "older"));
  show(isProtected ? place("burst", "lock", "protected") : place("cookie", "search", "none"));
}

for (const it of document.querySelectorAll("[data-text]")) it.textContent = text(it.dataset.text);
document.documentElement.lang = chrome.i18n.getUILanguage();
document.title = text("name");

// Tests open this page in a tab, where it has to be told which one is meant.
const given = Number(new URLSearchParams(location.search).get("tab"));
const tab = given || (await chrome.tabs.query({ active: true, currentWindow: true }))[0]?.id;

/** Shows what there is, and that Some isn't there if it can't be reached. */
async function look() {
  await showFound(tab);
  if (!(await isOn())) return;
  const { why } = await ask({ ask: "hello" });
  if (why === "missing" && (await isOn())) show(place("ghost", "link_off", "missing"));
}

const uses = document.getElementById("uses");
uses.checked = await isOn();
uses.onchange = async () => {
  uses.disabled = true;
  await ask({ ask: "turn", on: uses.checked });
  uses.disabled = false;
  await look();
};

const { taken } = await chrome.storage.session.get("taken");
const isTaken = taken && Date.now() - taken.at < LATELY;
if (isTaken) showTaken(taken);
else await look();
// What is found while it is open joins the list, unless something in it was pressed already.
chrome.storage.session.onChanged.addListener((changes) => {
  if (changes[`tab:${tab}`] && !isTaken && !document.querySelector(".waits, .done, .failed")) void showFound(tab);
});
