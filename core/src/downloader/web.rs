//! Asks for addresses as the browser did that found them.

use std::{
    collections::BTreeMap,
    io::Read,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use ureq::{
    Agent, Body,
    http::{HeaderMap, Response, header},
};
use url::Url;

/// How many addresses may lead to the next one
const HOPS: usize = 10;
/// Said where no browser was asked before
const AGENT: &str = "Mozilla/5.0 (compatible; Some)";

/// What the browser sent when it asked for a file, without which many servers refuse it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    /// With their names in small letters
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// Those of the hosts that the parts of a stream may be at
    #[serde(default)]
    pub cookies: Vec<Cookies>,
}

/// The cookies of a host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cookies {
    /// With the port, if it isn't the usual one
    pub host: String,
    /// As in the header
    pub value: String,
}

/// Why no answer that is of use came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Trouble {
    /// The connection failed or was lost.
    Network(String),
    /// The server answered with this status, and says to wait for so long.
    Status(u16, Option<Duration>),
}

pub(super) type Result<T> = std::result::Result<T, Trouble>;

pub(super) struct Answer {
    /// Where it came from in the end
    pub url: Url,
    pub status: u16,
    response: Response<Body>,
}

impl Answer {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.response.headers().get(name)?.to_str().ok()
    }

    /// The bytes of a header, which needn't be ASCII.
    pub fn raw(&self, name: &str) -> Option<&[u8]> {
        Some(self.response.headers().get(name)?.as_bytes())
    }

    pub fn kind(&self) -> String {
        self.header("content-type")
            .unwrap_or_default()
            .to_ascii_lowercase()
    }

    /// How many bytes the server says are coming, if they come as they are.
    pub fn length(&self) -> Option<u64> {
        if self.is_packed() {
            return None;
        }
        self.header("content-length")?.trim().parse().ok()
    }

    /// Whether what comes was packed for the way.
    pub fn is_packed(&self) -> bool {
        let packed = self.header("content-encoding");
        packed.is_some_and(|how| !how.is_empty() && !how.eq_ignore_ascii_case("identity"))
    }

    /// Where the bytes start that are coming, and how many the whole file has.
    pub fn range(&self) -> Option<(u64, Option<u64>)> {
        let range = self.header("content-range")?.trim().strip_prefix("bytes")?;
        let (place, whole) = range.trim().split_once('/')?;
        let start = place.split_once('-')?.0.trim().parse().ok()?;
        Some((start, whole.trim().parse().ok()))
    }

    pub fn body(&mut self) -> impl Read + '_ {
        let body = self.response.body_mut().with_config();
        body.limit(u64::MAX).reader()
    }
}

/// Which bytes to ask for.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Wanted<'a> {
    /// From the first up to the last one, or to the end
    pub range: Option<(u64, Option<u64>)>,
    /// What the file was marked with when its first bytes came. If it has another one by now, all of
    /// it comes.
    pub unless_changed: Option<&'a str>,
}

/// The connections of one download.
pub(super) struct Web {
    agent: Agent,
    first: Url,
    asked: Asked,
    /// The cookies of each host, with those that came on the way
    jar: Mutex<BTreeMap<String, BTreeMap<String, String>>>,
}

fn host(url: &Url) -> String {
    let name = url.host_str().unwrap_or_default();
    url.port()
        .map_or_else(|| name.to_owned(), |port| format!("{name}:{port}"))
}

impl Web {
    pub fn new(agent: Agent, first: &Url, asked: &Asked) -> Self {
        let mut jar: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        let own = asked
            .headers
            .get("cookie")
            .map(|value| (host(first), value));
        let others = asked.cookies.iter().map(|it| (it.host.clone(), &it.value));
        for (host, value) in others.chain(own) {
            let cookies = value
                .split(';')
                .filter_map(|cookie| cookie.trim().split_once('='));
            let cookies = cookies.map(|(name, value)| (name.to_owned(), value.to_owned()));
            jar.entry(host).or_default().extend(cookies);
        }
        Self {
            agent,
            first: first.clone(),
            asked: asked.clone(),
            jar: Mutex::new(jar),
        }
    }

    /// What is at `url`, wherever that leads.
    pub fn get(&self, url: &Url, wanted: Wanted) -> Result<Answer> {
        let mut url = url.clone();
        for _ in 0..HOPS {
            let response = self.once(&url, wanted)?;
            let status = response.status().as_u16();
            self.keep_cookies(&url, response.headers());
            match status {
                200 | 206 => {
                    return Ok(Answer {
                        url,
                        status,
                        response,
                    });
                }
                301 | 302 | 303 | 307 | 308 => {
                    let next = response.headers().get(header::LOCATION);
                    let next = next.and_then(|next| std::str::from_utf8(next.as_bytes()).ok());
                    let next = next.and_then(|next| url.join(next).ok());
                    let next = next.filter(|next| matches!(next.scheme(), "http" | "https"));
                    url = next.ok_or(Trouble::Status(status, None))?;
                }
                _ => {
                    let wait = response.headers().get(header::RETRY_AFTER);
                    let wait = wait.and_then(|wait| wait.to_str().ok()?.trim().parse().ok());
                    return Err(Trouble::Status(status, wait.map(Duration::from_secs)));
                }
            }
        }
        // It goes round in circles.
        Err(Trouble::Status(310, None))
    }

    fn once(&self, url: &Url, wanted: Wanted) -> Result<Response<Body>> {
        let mut request = self.agent.get(url.as_str());
        request = request
            .header("accept", "*/*")
            .header("accept-encoding", "identity");
        let is_home = url.origin() == self.first.origin();
        let headers = &self.asked.headers;
        if !headers.contains_key("user-agent") {
            request = request.header("user-agent", AGENT);
        }
        for (name, value) in headers {
            let goes = match name.as_str() {
                "accept-language" | "origin" | "referer" | "user-agent" => true,
                // Only the one it was meant for may know it.
                "authorization" => is_home,
                _ => false,
            };
            if goes {
                request = request.header(name, value);
            }
        }
        if let Some(cookies) = self.cookies(url) {
            request = request.header("cookie", cookies);
        }
        if let Some((from, to)) = wanted.range {
            let to = to.map(|to| to.to_string()).unwrap_or_default();
            request = request.header("range", format!("bytes={from}-{to}"));
            if let Some(mark) = wanted.unless_changed {
                request = request.header("if-range", mark);
            }
        }
        request
            .call()
            .map_err(|error| Trouble::Network(error.to_string()))
    }

    fn cookies(&self, url: &Url) -> Option<String> {
        let jar = self.jar.lock().unwrap_or_else(PoisonError::into_inner);
        let cookies = jar.get(&host(url)).filter(|cookies| !cookies.is_empty())?;
        let cookies = cookies
            .iter()
            .map(|(name, value)| format!("{name}={value}"));
        Some(cookies.collect::<Vec<String>>().join("; "))
    }

    /// Some servers only let through who comes back with what they gave.
    fn keep_cookies(&self, url: &Url, headers: &HeaderMap) {
        let mut jar = self.jar.lock().unwrap_or_else(PoisonError::into_inner);
        for cookie in headers.get_all(header::SET_COOKIE) {
            let cookie = cookie.to_str().ok().and_then(|it| it.split(';').next());
            if let Some((name, value)) = cookie.and_then(|cookie| cookie.split_once('=')) {
                let own = jar.entry(host(url)).or_default();
                own.insert(name.trim().to_owned(), value.trim().to_owned());
            }
        }
    }
}
