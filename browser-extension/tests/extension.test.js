import assert from "node:assert/strict";
import { test } from "node:test";

import { about, length } from "../popup/words.js";
import { kindOf, nameIn, shown, titleOf } from "../src/found.js";
import { lines, read } from "../src/hls.js";
import { fileName, isWanted, LARGE } from "../src/take.js";
import { isYouTube } from "../src/youtube.js";

const BASE = "https://cdn.example.com/film/main.m3u8?key=1";
const MAIN = `#EXTM3U
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="a",NAME="English, stereo",URI="sound.m3u8"
#EXT-X-STREAM-INF:BANDWIDTH=5000000,CODECS="avc1.64,mp4a.40.2",RESOLUTION=1920x800
1080/list.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=640x360
/film/360/list.m3u8
`;
const PARTS = "#EXTM3U\n#EXTINF:4.5,\n0.ts\n#EXTINF:5.5,\nhttps://other.example.com/1.ts\n#EXT-X-ENDLIST\n";

test("reads a main list", () => {
  const list = read(MAIN, BASE);
  assert.equal(list.isMain, true);
  assert.deepEqual(list.qualities.map((it) => it.url), ["https://cdn.example.com/film/1080/list.m3u8", "https://cdn.example.com/film/360/list.m3u8"]);
  assert.deepEqual(list.qualities.map(lines), [1080, 360]);
  assert.deepEqual(list.others, ["https://cdn.example.com/film/sound.m3u8"]);
});

test("reads a list of parts", () => {
  const list = read(PARTS, BASE);
  assert.equal(list.seconds, 10);
  assert.equal(list.isLive, false);
  assert.deepEqual(list.hosts, ["https://cdn.example.com", "https://other.example.com"]);
  assert.equal(read(PARTS.replace("#EXT-X-ENDLIST\n", ""), BASE).isLive, true);
  assert.equal(read("<html>", BASE), undefined);
});

test("tells a protected video from an encrypted one", () => {
  const key = (line) => read(PARTS.replace("#EXTINF", `#EXT-X-KEY:${line}\n#EXTINF`), BASE).isProtected;
  assert.equal(key('METHOD=AES-128,URI="key"'), false);
  assert.equal(key('METHOD=SAMPLE-AES,URI="skd://x",KEYFORMAT="com.apple.streamingkeydelivery"'), true);
  assert.equal(key('METHOD=SAMPLE-AES-CTR,KEYFORMAT="urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed"'), true);
});

test("knows what is worth showing", () => {
  const kind = (url, type, size, isPlayed) => kindOf({ url: `https://example.com/${url}`, type, size, isPlayed });
  assert.equal(kind("a.m3u8?x=1", "text/plain", 300), "stream");
  assert.equal(kind("list", "application/vnd.apple.mpegurl", 300), "stream");
  assert.equal(kind("a.mpd", "application/dash+xml", 300), "dash");
  assert.equal(kind("a.mp4", "video/mp4", 5e6), "file");
  assert.equal(kind("a.mp4", "video/mp4", 5e5), undefined);
  assert.equal(kind("a.mp4", "video/mp4", 5e5, true), "file");
  assert.equal(kind("0.ts", "video/mp2t", 5e6), undefined);
  assert.equal(kind("0.jpg", "video/mp4", 5e6), undefined);
  assert.equal(kind("a.json", "application/json", 5e6), undefined);
});

test("names files as people would", () => {
  const name = (path) => nameIn(`https://example.com/${path}`);
  assert.equal(name("Example%20Film.mp4?x=1"), "Example Film");
  assert.equal(name("example-trailer.mp4"), "example-trailer");
  for (const path of ["video.mp4", "720p.mp4", "index.mp4", "8f14e45fceea167a5a36dedd4bea2543.mp4", "a8Fk29dKs01LmQpz7.mp4", ""]) assert.equal(name(path), undefined);
  assert.equal(fileName("https://example.com/linux-desktop.iso?x"), "linux-desktop.iso");
});

test("leaves the site out of a title", () => {
  const title = (title, site) => titleOf(title, "https://www.example-films.com/a", site);
  assert.equal(title("Example Film - Example Films"), "Example Film");
  assert.equal(title("Films Inc | Example Film", "Films Inc"), "Example Film");
  assert.equal(title("Example Film - Part 2"), "Example Film - Part 2");
  assert.equal(title("(3) Example Film"), "Example Film");
  assert.equal(title("Example Films"), "Example Films");
  assert.equal(title(""), "example-films.com");
});

const page = { url: "https://example.com/watch", title: "Example Film" };
const item = (url, more) => ({ id: url, kind: "stream", url, size: 0, type: "", path: "https://example.com/watch", ...more });
const kept = (...items) => ({ items: Object.fromEntries(items.map((it) => [it.url, it])) });

test("shows a video once with all of its qualities", () => {
  const { entries } = shown(kept(
    item("https://cdn.example.com/film/1080/list.m3u8?key=2", { list: read(PARTS, BASE) }),
    item(BASE, { list: read(MAIN, BASE) }),
    item("https://cdn.example.com/film/sound.m3u8", { list: read(PARTS, BASE) }),
  ), page);
  assert.equal(entries.length, 1);
  assert.deepEqual([entries[0].id, entries[0].name, entries[0].seconds], [BASE, "Example Film", 10]);
  assert.deepEqual(entries[0].lines, [1080, 360]);
  assert.equal(entries[0].url, BASE);
  assert.equal(about(entries[0], (it) => it, "en"), "1080p · 0:10");
});

test("puts the film before the ad, and leaves its pieces out", () => {
  const ad = item("https://ads.example.com/ad.m3u8", { list: { ...read(PARTS, BASE), seconds: 15 } });
  const film = item("https://cdn.example.com/film.m3u8", { list: { ...read(PARTS, BASE), seconds: 5400 } });
  const piece = item("https://cdn.example.com/film.mp4", { kind: "file", size: 9e8 });
  const { entries } = shown(kept(ad, piece, film), page);
  assert.deepEqual(entries.map((it) => it.id), [film.url, ad.url]);
});

test("shows what belongs to the page that is open", () => {
  const old = item("https://cdn.example.com/old.m3u8", { path: "https://example.com/other" });
  const current = item("https://cdn.example.com/new.m3u8");
  assert.deepEqual(shown(kept(old, current), page).entries.map((it) => it.id), [current.url]);
  assert.equal(shown(kept(old), page).entries.length, 1);
});

test("offers nothing that is protected", () => {
  const isProtected = item(BASE, { list: { ...read(PARTS, BASE), isProtected: true } });
  assert.deepEqual(shown(kept(isProtected), page), { isProtected: true, entries: [] });
  assert.equal(shown({ ...kept(item(BASE)), drm: true }, page).entries.length, 0);
});

test("takes only large downloads that have just begun", () => {
  const now = Date.now();
  const download = { url: "https://example.com/a.iso", state: "in_progress", startTime: new Date(now).toISOString(), totalBytes: LARGE };
  assert.equal(isWanted(download, "GET", now), true);
  for (const other of [
    { totalBytes: LARGE - 1 }, { totalBytes: -1 }, { url: "blob:https://example.com/1" }, { byExtensionId: "x" },
    { url: "https://a.googlevideo.com/videoplayback" }, { state: "complete" }, { startTime: new Date(now - 60_000).toISOString() },
  ]) assert.equal(isWanted({ ...download, ...other }, "GET", now), false);
  assert.equal(isWanted(download, "POST", now), false);
});

test("knows YouTube, and what only sounds like it", () => {
  for (const url of ["https://www.youtube.com/watch?v=1", "https://music.youtube.com", "https://youtu.be/1", "https://www.youtube-nocookie.com/embed/1", "https://r1.googlevideo.com/videoplayback"]) assert.equal(isYouTube(url), true);
  for (const url of ["https://notyoutube.com/", "https://example.com/youtube.com", "https://youtube.com.example.com/", "null", "", undefined]) assert.equal(isYouTube(url), false);
});

test("writes lengths as players do", () => {
  assert.deepEqual([9, 75, 3723].map(length), ["0:09", "1:15", "1:02:03"]);
});
