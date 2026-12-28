//! What a downloaded file is called.

use url::Url;

use crate::download::file_name;

/// The endings of the kinds of files whose addresses often have none
const ENDINGS: [(&str, &str); 24] = [
    ("application/epub+zip", "epub"),
    ("application/gzip", "gz"),
    ("application/java-archive", "jar"),
    ("application/pdf", "pdf"),
    ("application/vnd.android.package-archive", "apk"),
    ("application/vnd.rar", "rar"),
    ("application/x-7z-compressed", "7z"),
    ("application/x-iso9660-image", "iso"),
    ("application/x-msdownload", "exe"),
    ("application/x-rar-compressed", "rar"),
    ("application/x-tar", "tar"),
    ("application/x-zip-compressed", "zip"),
    ("application/zip", "zip"),
    ("audio/aac", "aac"),
    ("audio/flac", "flac"),
    ("audio/mp4", "m4a"),
    ("audio/mpeg", "mp3"),
    ("audio/ogg", "ogg"),
    ("audio/wav", "wav"),
    ("video/mp4", "mp4"),
    ("video/quicktime", "mov"),
    ("video/webm", "webm"),
    ("video/x-matroska", "mkv"),
    ("video/x-msvideo", "avi"),
];

/// The endings of what makes the file, not of the file itself
const MAKERS: [&str; 7] = ["asp", "aspx", "cgi", "htm", "html", "jsp", "php"];

/// The name for the file at `url`: the one that was `given`, with or without its ending, or else the one its
/// server gives it in the header `disposition`, or the one in the address.
pub(super) fn name(
    given: Option<&str>,
    disposition: Option<&[u8]>,
    kind: &str,
    url: &Url,
) -> String {
    let named = disposition.and_then(named);
    let last = url.path_segments().and_then(|mut parts| parts.next_back());
    let last = last.map(decoded).filter(|name| !name.is_empty());
    let of_kind = of_kind(kind);
    let last = last.map(|name| match split(&name) {
        (start, ending) if of_kind.is_some() && MAKERS.contains(&ending) => start.to_owned(),
        _ => name,
    });
    let given = given.filter(|given| !given.trim().is_empty());
    let Some(name) = given.or(named.as_deref()).or(last.as_deref()) else {
        return whole(
            url.host_str().unwrap_or_default(),
            of_kind.unwrap_or_default(),
        );
    };
    let endings = [&named, &last]
        .into_iter()
        .flatten()
        .map(|name| split(name).1);
    let ending = endings
        .filter(|ending| !ending.is_empty())
        .chain(of_kind)
        .next();
    let ending = ending.unwrap_or_default();
    // Only one that wasn't given has its ending already.
    match split(name) {
        (name, own) if given.is_none() && !own.is_empty() => whole(name, own),
        _ => whole(without(name, ending), ending),
    }
}

/// `name` without `ending`, if it has it already.
fn without<'a>(name: &'a str, ending: &str) -> &'a str {
    let at = name.len().checked_sub(ending.len() + 1);
    let parts = at.and_then(|at| name.split_at_checked(at));
    let Some((start, end)) = parts.filter(|(start, _)| !start.is_empty()) else {
        return name;
    };
    match end.strip_prefix('.') {
        Some(own) if !own.is_empty() && own.eq_ignore_ascii_case(ending) => start,
        _ => name,
    }
}

/// `name` with `ending`, as every system allows it.
pub(super) fn whole(name: &str, ending: &str) -> String {
    let name = file_name(name);
    if ending.is_empty() {
        name
    } else {
        format!("{name}.{ending}")
    }
}

/// `name` and its ending, if that looks like one.
pub(super) fn split(name: &str) -> (&str, &str) {
    let Some((start, ending)) = name.rsplit_once('.') else {
        return (name, "");
    };
    let is_ending = (1..=8).contains(&ending.len())
        && ending.bytes().all(|byte| byte.is_ascii_alphanumeric())
        && !start.is_empty();
    if !is_ending {
        return (name, "");
    }
    // Such as "tar.gz"
    match start.strip_suffix(".tar") {
        Some(first) if !first.is_empty() => (first, &name[first.len() + 1..]),
        _ => (start, ending),
    }
}

fn of_kind(kind: &str) -> Option<&'static str> {
    let kind = kind.split(';').next().unwrap_or_default().trim();
    let known = ENDINGS.iter().find(|(it, _)| kind.eq_ignore_ascii_case(it));
    known.map(|(_, ending)| *ending)
}

/// The bytes `text` stands for, where `%20` is a space.
fn unescaped(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [byte, after @ ..] = rest {
        let hex = |at: usize| (*after.get(at)? as char).to_digit(16);
        match (byte, hex(0), hex(1)) {
            (b'%', Some(high), Some(low)) => {
                bytes.push((high << 4 | low) as u8);
                rest = &after[2..];
            }
            _ => {
                bytes.push(*byte);
                rest = after;
            }
        }
    }
    bytes
}

/// `text` without escapes, if it had any that make sense.
fn decoded(text: &str) -> String {
    String::from_utf8(unescaped(text)).unwrap_or_else(|_| text.to_owned())
}

/// The name in a header `Content-Disposition`: by RFC 6266 and, since many servers don't go by that,
/// also as bytes of UTF-8 or Latin-1, or escaped where it shouldn't be.
fn named(header: &[u8]) -> Option<String> {
    let header = match std::str::from_utf8(header) {
        Ok(header) => header.to_owned(),
        Err(_) => header.iter().map(|byte| char::from(*byte)).collect(),
    };
    let (mut plain, mut better) = (None, None);
    let mut rest = header.split_once(';')?.1;
    while !rest.trim().is_empty() {
        let (name, after) = rest.split_once('=')?;
        let after = after.trim_start();
        let value;
        if let Some(quoted) = after.strip_prefix('"') {
            let mut text = String::new();
            let mut letters = quoted.char_indices();
            let mut end = quoted.len();
            while let Some((at, letter)) = letters.next() {
                match letter {
                    '"' => {
                        end = at + 1;
                        break;
                    }
                    // A path of Windows has them unescaped.
                    '\\' if quoted[at + 1..].starts_with(['"', '\\']) => {
                        text.extend(letters.next().map(|(_, letter)| letter));
                    }
                    letter => text.push(letter),
                }
            }
            value = text;
            rest = quoted[end..].split_once(';').map_or("", |(_, rest)| rest);
        } else {
            let (text, next) = after.split_once(';').unwrap_or((after, ""));
            value = text.trim().to_owned();
            rest = next;
        }
        match name.trim().to_ascii_lowercase().as_str() {
            "filename*" => {
                let mut parts = value.splitn(3, '\'');
                let (set, text) = (parts.next()?, parts.nth(1));
                let bytes = unescaped(text.unwrap_or_default());
                better = if set.eq_ignore_ascii_case("utf-8") {
                    String::from_utf8(bytes).ok()
                } else {
                    Some(bytes.into_iter().map(char::from).collect())
                };
            }
            "filename" => plain = Some(decoded(&value)),
            _ => {}
        }
    }
    let name = better.filter(|name| !name.is_empty()).or(plain)?;
    // Some send a whole path.
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default().trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The links in what was `typed` or copied: one, or several of them with spaces or lines between.
pub fn links(typed: &str) -> Vec<String> {
    let link = |word: &str| match word.split_once("://") {
        Some((scheme, _)) => ["http", "https"]
            .iter()
            .any(|it| scheme.eq_ignore_ascii_case(it))
            .then(|| word.to_owned()),
        // As browsers show them.
        None => (!word.contains('\\') && word.split('/').next()?.contains('.'))
            .then(|| format!("https://{word}")),
    };
    let links: Option<Vec<_>> = typed.split_whitespace().map(link).collect();
    links.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_names_its_file() {
        let name = |header: &str| named(header.as_bytes());
        let some = |name: &str| Some(name.to_owned());
        assert_eq!(name("attachment; filename=\"a b.zip\""), some("a b.zip"));
        assert_eq!(name("attachment; filename=a.zip; size=5"), some("a.zip"));
        let both = "attachment; filename=\"a.zip\"; filename*=UTF-8''%C3%A7%20b.zip";
        assert_eq!(name(both), some("ç b.zip"));
        assert_eq!(name("attachment; filename=\"%C3%A7.zip\""), some("ç.zip"));
        assert_eq!(name("attachment; filename=\"100%.zip\""), some("100%.zip"));
        assert_eq!(name("attachment; filename=\"ç.zip\""), some("ç.zip"));
        assert_eq!(named(b"attachment; filename=\"\xe7.zip\""), some("ç.zip"));
        assert_eq!(
            name("attachment; filename=\"a\\\"b;c.zip\""),
            some("a\"b;c.zip")
        );
        assert_eq!(name("attachment; filename=\"C:\\a\\b.zip\""), some("b.zip"));
        assert_eq!(name("attachment; filename=\"../../b.zip\""), some("b.zip"));
        assert_eq!(name("attachment"), None);
        assert_eq!(name("attachment; filename=\"\""), None);
    }

    #[test]
    fn files_are_named_by_what_is_known() {
        let url = |url: &str| Url::parse(url).unwrap();
        let plain = url("https://example.com/files/linux%20desktop.iso?token=1");
        assert_eq!(name(None, None, "", &plain), "linux desktop.iso");
        let given = Some("Example: Film");
        assert_eq!(name(given, None, "", &plain), "Example_ Film.iso");
        let header: Option<&[u8]> = Some(b"attachment; filename=\"b.tar.gz\"");
        assert_eq!(name(None, header, "", &plain), "b.tar.gz");
        assert_eq!(name(given, header, "", &plain), "Example_ Film.tar.gz");
        let whole = |given, kind, url| name(Some(given), None, kind, url);
        assert_eq!(whole("Example.ISO", "", &plain), "Example.iso");
        assert_eq!(whole("filmçiso", "", &plain), "filmçiso.iso");
        assert_eq!(whole("aöso", "", &plain), "aöso.iso");
        assert_eq!(name(Some("a.tar.gz"), header, "", &plain), "a.tar.gz");
        let nameless = url("https://example.com/download");
        assert_eq!(whole("a.pdf", "application/pdf", &nameless), "a.pdf");
        assert_eq!(whole("a.txt", "", &nameless), "a.txt");
        assert_eq!(
            name(None, None, "application/zip", &nameless),
            "download.zip"
        );
        let made = url("https://example.com/get.php?file=1");
        assert_eq!(name(None, None, "application/zip", &made), "get.zip");
        let bare = url("https://example.com/");
        assert_eq!(name(None, None, "video/mp4; a=b", &bare), "example.com.mp4");
        assert_eq!(
            name(None, None, "", &url("https://example.com/v1.2 final")),
            "v1.2 final"
        );
    }

    #[test]
    fn links_are_found_in_what_is_pasted() {
        assert_eq!(
            links(" https://example.com/a.zip\n"),
            ["https://example.com/a.zip"]
        );
        assert_eq!(links("example.com/a.zip"), ["https://example.com/a.zip"]);
        let several = links("https://example.com/a HTTP://example.com/b\r\nexample.com/c");
        assert_eq!(several.len(), 3);
        for typed in ["", "  ", "two words", "ftp://example.com/a", "C:\\file.zip"] {
            assert!(links(typed).is_empty(), "{typed}");
        }
        // It would only download a part of what was meant.
        assert!(links("see https://example.com/a").is_empty());
    }
}
