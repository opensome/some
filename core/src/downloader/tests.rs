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
            heard.push(asked.clone());
            heard.len() > 1
        };
        let (now, manners) = (manners, manners.lock().unwrap().clone());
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

    fn place(&self, part: &Path, name: &str) -> io::Result<PathBuf> {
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
    wish.is_file = true;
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
        wish.is_file = true;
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
        is_file: true,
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
