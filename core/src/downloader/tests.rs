//! Against a server on this computer that behaves as badly as those out there.

use std::{
    io::{BufRead, BufReader, Write},
    net::{Shutdown, TcpListener, TcpStream},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    time::Instant,
};

use super::*;

/// How the server of a test behaves.
#[derive(Clone)]
struct Manners {
    content: Vec<u8>,
    /// What is at other addresses than that, if they aren't all the same
    files: Vec<(&'static str, Vec<u8>)>,
    ranges: bool,
    /// Ends each connection after so many bytes
    breaks_after: usize,
    /// How many connections may be sent something at once
    most: usize,
    /// How many milliseconds 256 KB take
    pace: u64,
    mark: &'static str,
    /// Lines of the header
    more: &'static str,
    /// Answers only once
    once: bool,
    /// Doesn't answer at all
    away: bool,
    /// The query without which it refuses
    key: &'static str,
}

impl Default for Manners {
    fn default() -> Self {
        Self {
            content: Vec::new(),
            files: Vec::new(),
            ranges: true,
            breaks_after: usize::MAX,
            most: usize::MAX,
            pace: 0,
            mark: "\"1\"",
            more: "Content-Type: application/zip\r\n",
            once: false,
            away: false,
            key: "",
        }
    }
}

struct Server {
    port: u16,
    manners: Arc<Mutex<Manners>>,
    heard: Arc<Mutex<Vec<String>>>,
    sent: Arc<AtomicUsize>,
    closed: Arc<AtomicBool>,
}

impl Server {
    fn new(manners: Manners) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Self {
            port: listener.local_addr().unwrap().port(),
            manners: Arc::new(Mutex::new(manners)),
            heard: Arc::default(),
            sent: Arc::default(),
            closed: Arc::default(),
        };
        let (manners, heard) = (server.manners.clone(), server.heard.clone());
        let (sent, closed) = (server.sent.clone(), server.closed.clone());
        let open = Arc::new(AtomicUsize::new(0));
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if closed.load(SeqCst) {
                    break;
                }
                let (manners, heard, sent, open) =
                    (manners.clone(), heard.clone(), sent.clone(), open.clone());
                thread::spawn(move || {
                    while Self::answer(&stream, &manners, &heard, &sent, &open).is_some() {}
                    _ = stream.shutdown(Shutdown::Both);
                });
            }
        });
        server
    }

    fn answer(
        mut stream: &TcpStream,
        manners: &Mutex<Manners>,
        heard: &Mutex<Vec<String>>,
        sent: &AtomicUsize,
        open: &AtomicUsize,
    ) -> Option<()> {
        let mut asked = String::new();
        let mut reader = BufReader::new(stream);
        while !asked.ends_with("\r\n\r\n") {
            if reader.read_line(&mut asked).ok()? == 0 {
                return None;
            }
        }
        let is_again = {
            let mut heard = heard.lock().unwrap();
            let line = asked.lines().next()?;
            let is_again = heard.iter().any(|it| it.lines().next() == Some(line));
            heard.push(asked.clone());
            is_again
        };
        let (now, mut manners) = (manners, manners.lock().unwrap().clone());
        if !manners.files.is_empty() {
            let path = asked.split([' ', '?']).nth(1)?;
            let mut files = manners.files.iter();
            let file = files.find(|(name, _)| path.strip_prefix('/') == Some(name));
            manners.content = file.map(|(_, bytes)| bytes.clone()).unwrap_or_default();
        }
        if manners.away {
            return None;
        }
        if asked.starts_with("GET /away") {
            let there = "HTTP/1.1 302 Found\r\nLocation: /file.zip?there\r\nSet-Cookie: way=1; Path=/\r\nContent-Length: 0\r\n\r\n";
            return stream.write_all(there.as_bytes()).ok();
        }
        let refuse = |status| {
            let mut stream = stream;
            stream
                .write_all(format!("HTTP/1.1 {status} No\r\nContent-Length: 0\r\n\r\n").as_bytes())
                .ok()
        };
        if (manners.once && is_again) || !asked.lines().next()?.contains(manners.key) {
            return refuse(403);
        }
        if open.fetch_add(1, SeqCst) >= manners.most {
            open.fetch_sub(1, SeqCst);
            return refuse(503);
        }
        let header = |name: &str| {
            let line = asked
                .lines()
                .find(|line| line.to_ascii_lowercase().starts_with(name))?;
            Some(line.split_once(": ")?.1.to_owned())
        };
        let range = header("range").filter(|_| manners.ranges);
        let range = range.filter(|_| header("if-range").is_none_or(|mark| mark == manners.mark));
        let size = manners.content.len();
        let (start, end) = match &range {
            Some(range) => {
                let (start, end) = range.strip_prefix("bytes=")?.split_once('-')?;
                (
                    start.parse().ok()?,
                    end.parse().map_or(size, |end: usize| end + 1),
                )
            }
            None => (0, size),
        };
        let head = match range {
            Some(_) => format!(
                "206 Partial Content\r\nContent-Range: bytes {start}-{}/{size}",
                end - 1
            ),
            None => "200 OK".to_owned(),
        };
        let head = format!(
            "HTTP/1.1 {head}\r\nETag: {}\r\nContent-Length: {}\r\n{}\r\n",
            manners.mark,
            end - start,
            manners.more
        );
        let mut done = stream.write_all(head.as_bytes()).ok();
        let ends = end.min(start.saturating_add(manners.breaks_after));
        for piece in manners.content[start..ends].chunks(256 * 1024) {
            if done.is_none() || now.lock().unwrap().away {
                done = None;
                break;
            }
            done = stream.write_all(piece).ok();
            sent.fetch_add(piece.len(), SeqCst);
            thread::sleep(Duration::from_millis(manners.pace));
        }
        open.fetch_sub(1, SeqCst);
        done.filter(|()| ends == end)
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}/{path}", self.port)
    }

    fn change(&self, change: impl FnOnce(&mut Manners)) {
        change(&mut self.manners.lock().unwrap());
    }

    fn sent(&self) -> usize {
        self.sent.load(SeqCst)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.closed.store(true, SeqCst);
        _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

/// A folder for one test, gone with it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("some-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn downloader(&self) -> Downloader {
        Downloader::new(self.0.join("kept"), Rooms(self.0.clone()))
    }

    /// The names of the files in the folder `name`.
    fn files(&self, name: &str) -> Vec<String> {
        let files = fs::read_dir(self.0.join(name)).into_iter().flatten();
        files
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}

struct Rooms(PathBuf);

impl Home for Rooms {
    fn parts(&self) -> PathBuf {
        self.0.join("parts")
    }

    fn place(&self, part: &Path, name: &str, _: Option<Saving>) -> io::Result<PathBuf> {
        crate::place_file(part, &self.0.join("files"), name)
    }
}

/// `size` bytes that are nowhere the same
fn content(size: usize) -> Vec<u8> {
    let mut number = 1u32;
    let bytes = (0..size / 4 + 1).flat_map(|_| {
        number = number.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        number.to_le_bytes()
    });
    bytes.take(size).collect()
}

/// The only download of `downloader`, once it is as `is` says.
fn wait(downloader: &Downloader, is: impl Fn(&Download) -> bool) -> Download {
    let started = Instant::now();
    let mut state = downloader.state().1;
    loop {
        let download = state.downloads.first().expect("there is one").clone();
        if is(&download) {
            return download;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "{download:?}");
        thread::sleep(Duration::from_millis(20));
        state = downloader.state().1;
    }
}

fn done(downloader: &Downloader) -> PathBuf {
    match wait(downloader, |it| !it.stage.is_active()).stage {
        Stage::Done(path) => path,
        stage => panic!("{stage:?}"),
    }
}

fn link(url: String) -> Wish {
    Wish {
        url,
        ..Wish::default()
    }
}

const MB: usize = 1 << 20;

#[test]
fn a_file_is_downloaded_over_several_connections() {
    let content = content(45 * MB + 7);
    let server = Server::new(Manners {
        content: content.clone(),
        pace: 2,
        ..Manners::default()
    });
    let folder = Folder::new();
    let downloader = folder.downloader();
    downloader
        .add(link(server.url("Example%20file.zip")))
        .unwrap();
    let path = done(&downloader);
    assert_eq!(path.file_name().unwrap(), "Example file.zip");
    assert!(fs::read(path).unwrap() == content);
    assert!(folder.files("parts").is_empty());
    // One looks, and five or more fetch.
    assert!(server.heard.lock().unwrap().len() >= 6);

    assert_eq!(downloader.add(link("ftp://example.com/a".to_owned())), None);
    assert_eq!(downloader.add(link("example".to_owned())), None);
}

#[test]
fn a_lost_connection_costs_nothing() {
    let content = content(30 * MB);
    let server = Server::new(Manners {
        content: content.clone(),
        breaks_after: 3 * MB,
        ..Manners::default()
    });
    let folder = Folder::new();
    let downloader = folder.downloader();
    let mut wish = link(server.url("a.zip"));
    wish.kind = Some(Kind::File);
    downloader.add(wish).unwrap();
    assert!(fs::read(done(&downloader)).unwrap() == content);
    // The first answer has all of the file, and may have more on the way than is wanted of it.
    assert!(server.sent() <= 34 * MB, "{}", server.sent());
}

#[test]
fn a_pause_and_a_closed_app_cost_nothing() {
    let content = content(40 * MB);
    let server = Server::new(Manners {
        content: content.clone(),
        pace: 20,
        ..Manners::default()
    });
    let folder = Folder::new();
    let downloader = folder.downloader();
    let id = downloader.add(link(server.url("a.zip"))).unwrap();
    wait(&downloader, |it| it.got > 8 * MB as u64);
    downloader.pause(&id);
    wait(&downloader, |it| it.stage == Stage::Paused);
    thread::sleep(Duration::from_millis(500));
    let paused = server.sent();
    thread::sleep(Duration::from_millis(500));
    assert_eq!(server.sent(), paused);

    downloader.resume(&id);
    wait(&downloader, |it| it.got > 20 * MB as u64);
    drop(downloader);
    // It goes on by itself, as nobody has paused it.
    let downloader = folder.downloader();
    assert!(downloader.state().1.downloads[0].got > 19 * MB as u64);
    assert!(fs::read(done(&downloader)).unwrap() == content);
    assert!(server.sent() < 52 * MB, "{}", server.sent());
    // What the browser told is only needed until then.
    drop(downloader);
    let downloader = folder.downloader();
    assert!(matches!(
        downloader.state().1.downloads[0].stage,
        Stage::Done(_)
    ));
    downloader.remove(&id);
    assert!(folder.files("kept").is_empty() && folder.files("files").len() == 1);
}

#[test]
fn it_waits_for_the_network_to_come_back() {
    let content = content(24 * MB);
    let server = Server::new(Manners {
        content: content.clone(),
        pace: 20,
        ..Manners::default()
    });
    let folder = Folder::new();
    let downloader = folder.downloader();
    downloader.add(link(server.url("a.zip"))).unwrap();
    wait(&downloader, |it| it.got > 4 * MB as u64);
    server.change(|manners| manners.away = true);
    wait(&downloader, |it| it.stage == Stage::Reconnecting);
    server.change(|manners| manners.away = false);
    assert!(fs::read(done(&downloader)).unwrap() == content);
}

#[test]
fn a_file_that_changed_is_downloaded_anew() {
    let server = Server::new(Manners {
        content: content(20 * MB),
        pace: 20,
        ..Manners::default()
    });
    let folder = Folder::new();
    let downloader = folder.downloader();
    let id = downloader.add(link(server.url("a.zip"))).unwrap();
    wait(&downloader, |it| it.got > 4 * MB as u64);
    downloader.pause(&id);
    let mut newer = content(20 * MB);
    newer.reverse();
    server.change(|manners| (manners.content, manners.mark) = (newer.clone(), "\"2\""));
    downloader.resume(&id);
    assert!(fs::read(done(&downloader)).unwrap() == newer);
}

#[test]
fn servers_may_be_as_strict_as_they_like() {
    let content = content(20 * MB);
    let strict = |manners: Manners| {
        let server = Server::new(Manners {
            content: content.clone(),
            pace: 2,
            ..manners
        });
        let folder = Folder::new();
        let downloader = folder.downloader();
        let mut wish = link(server.url("a.zip"));
        wish.kind = Some(Kind::File);
        downloader.add(wish).unwrap();
        assert!(fs::read(done(&downloader)).unwrap() == content);
    };
    // One connection at a time
    strict(Manners {
        most: 1,
        ..Manners::default()
    });
    // No parts
    strict(Manners {
        ranges: false,
        ..Manners::default()
    });
    // A link that only works once
    strict(Manners {
        once: true,
        ..Manners::default()
    });
}

#[test]
fn a_link_that_ran_out_is_replaced_by_the_next_one() {
    let content = content(20 * MB);
    let server = Server::new(Manners {
        content: content.clone(),
        pace: 20,
        key: "key=1",
        ..Manners::default()
    });
    let folder = Folder::new();
    let downloader = folder.downloader();
    let wish = |key: &str| Wish {
        size: Some(20 * MB as u64),
        kind: Some(Kind::File),
        ..link(server.url(&format!("a.zip?key={key}")))
    };
    let id = downloader.add(wish("1")).unwrap();
    wait(&downloader, |it| it.got > 8 * MB as u64);
    server.change(|manners| (manners.key, manners.breaks_after) = ("key=2", 0));
    downloader.pause(&id);
    downloader.resume(&id);
    let failed = wait(&downloader, |it| !it.stage.is_active());
    assert_eq!(failed.stage, Stage::Failed(Failure::Refused));
    server.change(|manners| manners.breaks_after = usize::MAX);
    let before = server.sent();
    assert_eq!(downloader.add(wish("2")).unwrap(), id);
    assert!(fs::read(done(&downloader)).unwrap() == content);
    assert!(server.sent() - before < 13 * MB);
}

#[test]
fn the_server_hears_what_the_browser_said() {
    let server = Server::new(Manners {
        content: content(1000),
        ..Manners::default()
    });
    let folder = Folder::new();
    let downloader = folder.downloader();
    let wish = format!(
        r#"{{"url":"{}","name":"Example: file","headers":{{"referer":"https://example.com/","user-agent":"Browser","cookie":"a=1; b=2","x-other":"1"}},"cookies":[{{"host":"example.com","value":"c=3"}}]}}"#,
        server.url("away")
    );
    downloader
        .add(serde_json::from_str(&wish).unwrap())
        .unwrap();
    assert_eq!(done(&downloader).file_name().unwrap(), "Example_ file.zip");
    let heard = server.heard.lock().unwrap();
    assert!(
        heard[0].contains("referer: https://example.com/")
            && heard[0].contains("user-agent: Browser")
    );
    assert!(heard[0].contains("cookie: a=1; b=2\r\n") && !heard[0].contains("x-other"));
    // What it was given on the way comes along.
    assert!(
        heard[1].starts_with("GET /file.zip?there")
            && heard[1].contains("cookie: a=1; b=2; way=1\r\n")
    );
    drop(heard);
    let kept = folder.files("kept");
    let kept = fs::read_to_string(folder.0.join("kept").join(&kept[0])).unwrap();
    assert!(!kept.contains("a=1"));
}

#[test]
fn what_cannot_be_downloaded_says_why() {
    let fails = |manners: Manners, expected| {
        let server = Server::new(Manners {
            content: b"<html>".to_vec(),
            ..manners
        });
        let folder = Folder::new();
        let downloader = folder.downloader();
        downloader.add(link(server.url("a"))).unwrap();
        let ended = wait(&downloader, |it| !it.stage.is_active());
        assert_eq!(ended.stage, Stage::Failed(expected));
    };
    let more = "Content-Type: text/html\r\n";
    fails(
        Manners {
            more,
            ..Manners::default()
        },
        Failure::Page,
    );
    fails(
        Manners {
            key: "b",
            ..Manners::default()
        },
        Failure::Refused,
    );
}

#[test]
fn a_removed_download_leaves_nothing_behind() {
    let server = Server::new(Manners {
        content: content(20 * MB),
        pace: 20,
        ..Manners::default()
    });
    let folder = Folder::new();
    let downloader = folder.downloader();
    let id = downloader.add(link(server.url("a.zip"))).unwrap();
    wait(&downloader, |it| it.got > 0);
    downloader.remove(&id);
    assert!(downloader.state().1.downloads.is_empty());
    let started = Instant::now();
    while !folder.files("parts").is_empty() || !folder.files("kept").is_empty() {
        assert!(started.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(50));
    }
}

fn data(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/data/stream/{name}", env!("CARGO_MANIFEST_DIR"));
    fs::read(path).unwrap()
}

/// The list of two parts of two seconds, with `head` before them and `between` them.
fn list(head: &str, first: &str, between: &str, second: &str) -> Vec<u8> {
    let list = format!(
        "#EXTM3U\n#EXT-X-TARGETDURATION:2\n{head}#EXTINF:2,\n{first}\n{between}#EXTINF:2,\n{second}\n#EXT-X-ENDLIST\n"
    );
    list.into_bytes()
}

/// How the video in the parts `0.ts` and `1.ts` is served.
fn packed() -> Manners {
    let list = list("", "0.ts", "", "1.ts");
    Manners {
        files: vec![
            ("list.m3u8", list),
            ("0.ts", data("0.ts")),
            ("1.ts", data("1.ts")),
        ],
        more: "",
        ..Manners::default()
    }
}

/// Downloads the list `name` of a server with `manners`, choosing the last quality.
fn watch(manners: Manners, name: &str, saving: Saving) -> (Folder, PathBuf) {
    let server = Server::new(manners);
    let folder = Folder::new();
    let downloader = folder.downloader();
    let id = downloader.add(link(server.url(name))).unwrap();
    let found = wait(&downloader, |it| !it.stage.is_active());
    let video = found.video.unwrap_or_else(|| panic!("{:?}", found.stage));
    assert_eq!(video.seconds, 4.);
    let choice = Choice {
        name: "Example: film".to_owned(),
        quality: video.qualities.len() - 1,
        sound: 0,
        saving,
    };
    downloader.choose(&id, choice);
    let path = done(&downloader);
    assert!(folder.files("parts").is_empty());
    (folder, path)
}

/// Whether the file at `path` is the whole video.
fn is_whole(path: &Path, saving: Saving) {
    let media = crate::media::Media::read(&mut fs::File::open(path).unwrap()).unwrap();
    let about = media.about();
    assert!((about.seconds - 4.).abs() < 0.25, "{}", about.seconds);
    assert_eq!(
        (about.pictures, about.sounds.len()),
        (saving == Saving::Video, 1)
    );
    if saving == Saving::Video {
        // Each second starts with a picture that needs no other. All are shown a little later than
        // they are decoded, and the sound as well.
        let starts = media.starts();
        assert_eq!(starts.len(), 4);
        for (second, start) in starts.into_iter().enumerate() {
            assert!((start - second as f64).abs() < 0.25, "{start}");
        }
    }
}

#[test]
fn a_video_becomes_one_file() {
    let (_folder, path) = watch(packed(), "list.m3u8", Saving::Video);
    assert_eq!(path.file_name().unwrap(), "Example_ film.mp4");
    is_whole(&path, Saving::Video);
    let (_folder, path) = watch(packed(), "list.m3u8", Saving::Sound);
    assert_eq!(path.extension().unwrap(), "m4a");
    is_whole(&path, Saving::Sound);
}

#[test]
fn a_video_may_be_disguised() {
    let mut manners = packed();
    // As some film sites do
    for (_, bytes) in &mut manners.files[1..] {
        *bytes = [&b"\x89PNG\r\n\x1a\n G G"[..], bytes].concat();
    }
    manners.files[0].0 = "list.txt";
    manners.more = "Content-Type: text/plain\r\n";
    let (_folder, path) = watch(manners, "list.txt", Saving::Video);
    is_whole(&path, Saving::Video);
}

#[test]
fn a_video_may_be_encrypted() {
    use aes::cipher::{BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};
    let key = *b"0123456789abcdef";
    let encrypted = |bytes: Vec<u8>, start: u128| {
        let cipher = cbc::Encryptor::<aes::Aes128>::new(&key.into(), &start.to_be_bytes().into());
        cipher.encrypt_padded_vec::<Pkcs7>(&bytes)
    };
    let mut manners = packed();
    let head = "#EXT-X-MEDIA-SEQUENCE:5\n#EXT-X-KEY:METHOD=AES-128,URI=\"key\"\n";
    let next = "#EXT-X-KEY:METHOD=AES-128,URI=\"key\",IV=0x1F\n";
    manners.files = vec![
        ("list.m3u8", list(head, "0.ts", next, "1.ts")),
        ("0.ts", encrypted(data("0.ts"), 5)),
        ("1.ts", encrypted(data("1.ts"), 0x1f)),
        ("key", key.to_vec()),
    ];
    let (_folder, path) = watch(manners, "list.m3u8", Saving::Video);
    is_whole(&path, Saving::Video);
}

#[test]
fn pictures_and_sound_may_come_apart() {
    let main = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"b\",URI=\"sound.m3u8\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=9000,RESOLUTION=1920x1080,AUDIO=\"a\"\npictures.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=900,RESOLUTION=640x360,AUDIO=\"a\"\npictures.m3u8\n";
    let list = |name: &str| {
        let head = format!("#EXT-X-MAP:URI=\"{name}.mp4\"\n");
        list(&head, &format!("{name}0.m4s"), "", &format!("{name}1.m4s"))
    };
    let mut files = vec![
        ("main.m3u8", main.as_bytes().to_vec()),
        ("pictures.m3u8", list("pictures")),
        ("sound.m3u8", list("sound")),
    ];
    let names = ["pictures.mp4", "pictures0.m4s", "pictures1.m4s"];
    files.extend(names.map(|name| (name, data(name))));
    files.extend(["sound.mp4", "sound0.m4s", "sound1.m4s"].map(|name| (name, data(name))));
    let manners = Manners {
        files,
        more: "",
        ..Manners::default()
    };
    for saving in [Saving::Video, Saving::Sound] {
        let (_folder, path) = watch(manners.clone(), "main.m3u8", saving);
        is_whole(&path, saving);
    }
}

#[test]
fn a_clock_may_start_anew() {
    // The same part twice, as in a video with an ad in it
    let mut manners = packed();
    for between in ["#EXT-X-DISCONTINUITY\n", ""] {
        manners.files[0].1 = list("", "0.ts", between, "0.ts?again");
        let (_folder, path) = watch(manners.clone(), "list.m3u8", Saving::Video);
        if !between.is_empty() {
            is_whole(&path, Saving::Video);
        }
    }
}

#[test]
fn a_video_goes_on_with_another_address() {
    let mut manners = packed();
    manners.files[2].1.clear();
    let list = String::from_utf8(manners.files[0].1.clone()).unwrap();
    let server = Server::new(manners);
    let folder = Folder::new();
    let downloader = folder.downloader();
    let wish = |path: &str| Wish {
        kind: Some(Kind::Stream),
        page: Some("https://example.com/film".to_owned()),
        name: Some("Example film".to_owned()),
        list: Some(list.clone()),
        ..link(server.url(path))
    };
    let id = downloader.add(wish("list.m3u8?1")).unwrap();
    let film = wait(&downloader, |it| it.stage == Stage::Choosing);
    assert!(film.guessed, "no list says how large it is");
    // The page had it already.
    assert!(server.heard.lock().unwrap().is_empty());
    let choice = Choice {
        name: "Example film".to_owned(),
        quality: 0,
        sound: 0,
        saving: Saving::Video,
    };
    downloader.choose(&id, choice);
    let failed = wait(&downloader, |it| !it.stage.is_active());
    assert_eq!(failed.stage, Stage::Failed(Failure::Unreadable));
    assert_eq!(failed.got, data("0.ts").len() as u64);

    server.change(|manners| {
        manners
            .files
            .push(("new/list.m3u8", manners.files[0].1.clone()));
        manners.files.push(("new/1.ts", data("1.ts")));
    });
    server.heard.lock().unwrap().clear();
    assert_eq!(downloader.add(wish("new/list.m3u8")).unwrap(), id);
    is_whole(&done(&downloader), Saving::Video);
    let heard = server.heard.lock().unwrap();
    assert!(!heard.iter().any(|it| it.contains("0.ts")));
}

/// A file of `name` whose start says where its `count` parts are, and where that stands in it.
fn indexed(name: &str, count: usize) -> (Vec<u8>, String) {
    let parts: Vec<Vec<u8>> = (0..count)
        .map(|at| data(&format!("{name}{at}.m4s")))
        .collect();
    let mut index = Vec::new();
    index.extend((32 + 12 * count as u32).to_be_bytes());
    index.extend(b"sidx");
    for number in [0u32, 1, 1000, 0, 0, count as u32] {
        index.extend(number.to_be_bytes());
    }
    for part in &parts {
        let length = 4000 / count as u32;
        for number in [part.len() as u32, length, 0x9000_0000] {
            index.extend(number.to_be_bytes());
        }
    }
    let head = data(&format!("{name}.mp4"));
    let place = format!("{}-{}", head.len(), head.len() + index.len() - 1);
    ([head, index, parts.concat()].concat(), place)
}

#[test]
fn a_dash_list_becomes_a_file() {
    let list = |pictures: &str, sound: &str| {
        let list = format!(
            r#"<?xml version="1.0"?><MPD type="static" mediaPresentationDuration="PT4S"><Period><AdaptationSet mimeType="video/mp4"><Representation id="pictures" width="1280" height="720">{pictures}</Representation></AdaptationSet><AdaptationSet mimeType="audio/mp4"><Representation id="sound">{sound}</Representation></AdaptationSet></Period></MPD>"#
        );
        list.into_bytes()
    };
    let ((pictures, at), (sound, sound_at)) = (indexed("pictures", 2), indexed("sound", 3));
    // As from servers that call every file the same but for the query
    let base = |name: &str, at: &str| {
        format!(r#"<BaseURL>{name}?a=1&amp;b</BaseURL><SegmentBase indexRange="{at}"/>"#)
    };
    let size = pictures.len() + sound.len();
    let mut files = vec![
        ("list", list(&base("p", &at), &base("s", &sound_at))),
        ("p", pictures),
        ("s", sound),
    ];
    let manners = |files| Manners {
        files,
        more: "Content-Type: application/dash+xml\r\n",
        ..Manners::default()
    };
    let (_folder, path) = watch(manners(files.clone()), "list", Saving::Video);
    is_whole(&path, Saving::Video);
    assert!(fs::metadata(&path).unwrap().len() < size as u64 + 4096);
    let (_folder, path) = watch(manners(files.clone()), "list", Saving::Sound);
    is_whole(&path, Saving::Sound);

    let template = r#"<SegmentTemplate initialization="$RepresentationID$.mp4" media="$RepresentationID$$Number$.m4s" startNumber="0" timescale="3" duration="LENGTH"/>"#;
    let of = |length| template.replace("LENGTH", length);
    files = vec![("list", list(&of("6"), &of("4")))];
    for name in [
        "pictures.mp4",
        "pictures0.m4s",
        "pictures1.m4s",
        "sound.mp4",
        "sound0.m4s",
        "sound1.m4s",
        "sound2.m4s",
    ] {
        files.push((name, data(name)));
    }
    let (_folder, path) = watch(manners(files), "list", Saving::Video);
    is_whole(&path, Saving::Video);
}

#[test]
fn lists_that_a_page_has_made_come_with_it() {
    let server = Server::new(packed());
    let folder = Folder::new();
    let downloader = folder.downloader();
    let made = |name: &str| format!("blob:https://example.com/{name}");
    let main = format!(
        "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=9,RESOLUTION=1920x1080\n{}\n#EXT-X-STREAM-INF:BANDWIDTH=5,RESOLUTION=1280x720\n{}\n",
        made("1"),
        made("2")
    );
    let parts = list("", &server.url("0.ts"), "", &server.url("1.ts"));
    let parts = String::from_utf8(parts).unwrap();
    let wish = Wish {
        kind: Some(Kind::Stream),
        list: Some(main),
        lists: [(made("1"), parts.clone()), (made("2"), parts)].into(),
        pick: Some(Pick {
            lines: 720,
            sound: None,
        }),
        ..link(made("0"))
    };
    downloader.add(wish.clone()).unwrap();
    is_whole(&done(&downloader), Saving::Video);
    // Without them there is nothing to ask for.
    let alone = Wish {
        list: None,
        ..wish.clone()
    };
    assert!(downloader.add(alone).is_none());
    let lists = BTreeMap::new();
    let id = downloader.add(Wish { lists, ..wish }).unwrap();
    let started = Instant::now();
    loop {
        let all = downloader.state().1.downloads;
        let own = all.iter().find(|it| it.id == id).unwrap();
        if !own.stage.is_active() {
            assert_eq!(own.stage, Stage::Failed(Failure::Unreadable));
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn what_was_picked_already_is_not_asked() {
    let mut manners = packed();
    let main = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=9,RESOLUTION=1920x1080\nbetter.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=5,RESOLUTION=1280x720\nlist.m3u8\n";
    let parts = manners.files[0].1.clone();
    manners.files.push(("main.m3u8", main.into()));
    manners.files.push(("better.m3u8", parts));
    let server = Server::new(manners);
    let folder = Folder::new();
    let downloader = folder.downloader();
    let wish = |lines| Wish {
        kind: Some(Kind::Stream),
        name: Some("Example film vol.2".to_owned()),
        pick: Some(Pick { lines, sound: None }),
        ..link(server.url("main.m3u8"))
    };
    let id = downloader.add(wish(720)).unwrap();
    let path = done(&downloader);
    is_whole(&path, Saving::Video);
    assert!(path.ends_with("Example film vol.2.mp4"), "{path:?}");
    let heard = |name: &str| {
        let heard = server.heard.lock().unwrap();
        heard.iter().filter(|it| it.contains(name)).count()
    };
    // The best one is only looked at for how long the video is.
    assert_eq!((heard("better.m3u8"), heard("list.m3u8")), (1, 1));
    // Any that isn't there anymore becomes the next worse one.
    downloader.remove(&id);
    downloader.add(wish(900)).unwrap();
    done(&downloader);
    assert_eq!(heard("list.m3u8"), 2);
}

#[test]
fn some_videos_cannot_be_downloaded() {
    let fails = |change: &dyn Fn(String) -> String, expected| {
        let mut manners = packed();
        let list = String::from_utf8(manners.files[0].1.clone()).unwrap();
        manners.files[0].1 = change(list).into_bytes();
        let server = Server::new(manners);
        let folder = Folder::new();
        let downloader = folder.downloader();
        downloader.add(link(server.url("list.m3u8"))).unwrap();
        let ended = wait(&downloader, |it| !it.stage.is_active());
        assert_eq!(ended.stage, Stage::Failed(expected));
    };
    fails(&|list| list.replace("#EXT-X-ENDLIST", ""), Failure::Live);
    let key = "#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://a\"\n#EXTINF";
    fails(&|list| list.replacen("#EXTINF", key, 1), Failure::Protected);
    fails(&|_| "<html>".to_owned(), Failure::Unreadable);
}
