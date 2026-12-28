import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { about, length } from "../popup/words.js";
import { kindOf, nameIn, shown, spot, titleOf } from "../src/found.js";
import { lines, picks, pieces, read } from "../src/hls.js";
import { guess } from "../src/sizes.js";
import { isWanted, nameFor } from "../src/take.js";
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

test("reads a DASH list", () => {
  const track = (id, more, inside = `<BaseURL>?a=${id}&amp;b=1</BaseURL><SegmentBase indexRange="9-99"/>`) => `<Representation id="${id}" ${more}>${inside}</Representation>`;
  const of = (video, more = "") => `<?xml version="1.0"?>\n<MPD ${more} mediaPresentationDuration="PT1H0M10.5S"><!-- <Period> --><Period>
    <AdaptationSet mimeType="video/mp4">${video}</AdaptationSet><AdaptationSet mimeType="video/webm">${track(9, 'height="2160"')}</AdaptationSet>
    <AdaptationSet contentType="audio" lang="en">${track(3, 'bandwidth="10" codecs="mp4a.40.2"')}${track(4, 'bandwidth="20" codecs="mp4a.40.2"')}</AdaptationSet>
    <AdaptationSet contentType="audio" lang="de"><Role value='main'/>${track(5, 'bandwidth="30" codecs="mp4a.40.2"')}</AdaptationSet></Period></MPD>`;
  const base = "https://cdn.example.com/?type=1";
  const list = read(of(track(1, 'bandwidth="100" width="640" height="360"') + track(2, 'bandwidth="900" width="1920" height="1080" frameRate="30000/1001"')), base);
  assert.deepEqual([list.seconds, list.isLive, list.isProtected, list.hosts], [3610.5, false, false, ["https://cdn.example.com"]]);
  assert.deepEqual(list.qualities[1].files, ["https://cdn.example.com/?a=2&b=1", "https://cdn.example.com/?a=5&b=1"]);
  const sounds = ["de", "en"];
  assert.deepEqual(picks(list), [{ lines: 1080, bits: undefined, size: undefined, sounds }, { lines: 360, bits: undefined, size: undefined, sounds }]);

  const { entries } = shown({ items: { a: { id: "1", kind: "stream", url: base, list } } }, { title: "Film" });
  assert.deepEqual([entries.length, entries[0].seconds, entries[0].qualities.length], [1, 3610.5, 2]);

  const locked = read(of(track(1, "", '<cenc:ContentProtection schemeIdUri="a"/>'), 'type="dynamic"'), base);
  assert.deepEqual([locked.isLive, locked.isProtected, locked.qualities[0].files], [true, true, undefined]);
  assert.equal(read("<html><body>MPD</body></html>", base), undefined);
});

test("tells apart what is at one place", () => {
  const at = (kind, query, more) => spot({ kind, url: `https://cdn.example.com/${query}`, ...more });
  assert.equal(at("stream", "?a=1"), at("stream", "?a=2"));
  assert.notEqual(at("stream", "?a=1"), at("file", "?a=1", { size: 5 }));
  assert.notEqual(at("file", "?a=1", { size: 5, isPlayed: true }), at("file", "?a=2", { size: 6, isPlayed: true }));
  assert.equal(at("file", "a.mp4?a=1", { size: 5, isPlayed: true }), at("file", "a.mp4?a=2", { size: 6 }));
});

test("offers each quality once, as Some takes it", () => {
  const sound = (name, more = "") => `#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="a",NAME="${name}",URI="${name}.m3u8"${more}\n`;
  const quality = (more) => `#EXT-X-STREAM-INF:${more},AUDIO="a"\n${more.length}.m3u8\n`;
  const list = read(`#EXTM3U\n${sound("Dubbed")}${sound("Original", ",DEFAULT=YES")}${quality("BANDWIDTH=5,RESOLUTION=1280x720")}${quality('BANDWIDTH=9,RESOLUTION=1920x1080,CODECS="hvc1,mp4a"')}${quality('BANDWIDTH=8,AVERAGE-BANDWIDTH=7,RESOLUTION=1920x1080,CODECS="avc1.64,mp4a.40"')}${quality("BANDWIDTH=1")}`, BASE);
  const sounds = ["Original", "Dubbed"];
  assert.deepEqual(picks(list), [{ lines: 1080, bits: 7, size: undefined, sounds }, { lines: 720, bits: undefined, size: undefined, sounds }]);
});

test("guesses a size from some of the parts", async () => {
  const text = `#EXTM3U\n${"#EXTINF:4,\na.ts\n".repeat(99)}#EXTINF:2,\nhttps://other.example.com/b.ts\n#EXT-X-ENDLIST\n`;
  const parts = pieces(text, BASE);
  assert.deepEqual([parts.length, parts[0].url, parts[99]], [100, "https://cdn.example.com/film/a.ts", { url: "https://other.example.com/b.ts", seconds: 2, bytes: undefined }]);
  let asked = 0;
  const every = (size) => async (urls) => urls.map((_, at) => ((asked += 1), size(at)));
  assert.equal(await guess(parts, every((at) => (at % 2 ? 100 : 300))), 19900);
  assert.equal(asked, 8);
  assert.equal(await guess(parts, every((at) => (at < 3 ? 100 : 0))), 0);
  assert.equal(await guess([], every(() => 1)), 0);
  const told = pieces("#EXTINF:4,\n#EXT-X-BYTERANGE:50@0\na.ts\n#EXTINF:4,\n#EXT-X-BYTERANGE:60\na.ts\n", BASE);
  assert.equal(await guess(told, () => assert.fail()), 110);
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
  assert.equal(kind("a.mpd", "application/dash+xml", 300), "stream");
  assert.equal(kind("?a=1", "application/dash+xml", 300), "stream");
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
  assert.deepEqual(entries[0].qualities, [{ lines: 1080, size: undefined, sounds: [] }, { lines: 360, size: undefined, sounds: [] }]);
  assert.equal(entries[0].url, BASE);
  assert.equal(about(entries[0], (it) => it, "en"), "video · 0:10");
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

test("takes each download that can be asked for again", () => {
  const download = { url: "https://example.com/a.iso", mime: "application/octet-stream" };
  assert.equal(isWanted(download), true);
  assert.equal(isWanted({ url: "https://example.com/get?id=1" }), true);
  for (const other of [{ url: "blob:https://example.com/1" }, { url: "data:text/plain,a" }, { byExtensionId: "x" }, { mime: "text/html" }, { finalUrl: "https://a.googlevideo.com/videoplayback" }]) assert.equal(isWanted({ ...download, ...other }), false);
  assert.equal(isWanted(download, "POST"), false);
});

test("calls a download what the browser does", () => {
  const name = (filename, path) => nameFor(filename, `https://example.com/${path}`);
  assert.equal(name("given.txt", "plain.txt"), "given.txt");
  assert.equal(name("report.pdf", "download?id=1.zip"), "report.pdf");
  assert.equal(name("report.pdf", "get.php"), undefined);
  assert.equal(name("", "a.zip"), undefined);
});

test("knows YouTube, and what only sounds like it", () => {
  for (const url of ["https://www.youtube.com/watch?v=1", "https://music.youtube.com", "https://youtu.be/1", "https://www.youtube-nocookie.com/embed/1", "https://r1.googlevideo.com/videoplayback"]) assert.equal(isYouTube(url), true);
  for (const url of ["https://notyoutube.com/", "https://example.com/youtube.com", "https://youtube.com.example.com/", "null", "", undefined]) assert.equal(isYouTube(url), false);
});

test("writes lengths as players do", () => {
  assert.deepEqual([9, 75, 3723].map(length), ["0:09", "1:15", "1:02:03"]);
});

test("has its texts in each language", () => {
  const texts = (language) => Object.keys(JSON.parse(readFileSync(new URL(`../_locales/${language}/messages.json`, import.meta.url))));
  assert.deepEqual(texts("tr"), texts("en"));
});
