//! Links to YouTube and YouTube Music.

/// What a link leads to, by its ID.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Linked {
    Song(String),
    /// A video, a live stream, or a Short
    Video(String),
}

impl Linked {
    /// What `typed` leads to, if all of it is a link to something that plays. It can be without its
    /// `https://`. Nothing but the ID is taken from it, and only if it looks like one.
    pub fn read(typed: &str) -> Option<Self> {
        /// Those whose next part is the ID
        const PATHS: [&str; 4] = ["shorts", "live", "embed", "v"];
        let address = match typed.trim().split_once("://") {
            Some((scheme, rest)) if matches!(&*scheme.to_ascii_lowercase(), "https" | "http") => {
                rest
            }
            Some(_) => return None,
            None => typed.trim(),
        };
        let address = address.split('#').next()?;
        let (place, query) = address.split_once('?').unwrap_or((address, ""));
        let mut parts = place.split('/').filter(|part| !part.is_empty());
        let host = parts.next()?.to_ascii_lowercase();
        let host = host.strip_prefix("www.").unwrap_or(&host);
        let host = host.strip_prefix("m.").unwrap_or(host);
        let id = match (host, parts.next()?) {
            ("youtu.be", id) => id,
            ("youtube.com" | "music.youtube.com", "watch") => query
                .split('&')
                .find_map(|value| value.strip_prefix("v="))?,
            ("youtube.com" | "music.youtube.com", path) if PATHS.contains(&path) => parts.next()?,
            _ => return None,
        };
        let fits = |letter: u8| letter.is_ascii_alphanumeric() || b"-_".contains(&letter);
        if id.len() != 11 || !id.bytes().all(fits) {
            return None;
        }
        Some(if host == "music.youtube.com" {
            Self::Song(id.into())
        } else {
            Self::Video(id.into())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "a-Video_123";

    #[test]
    fn links_to_what_plays_are_read() {
        let video = Some(Linked::Video(ID.into()));
        for link in [
            "https://www.youtube.com/watch?v=a-Video_123&t=42s",
            "https://m.youtube.com/watch?feature=share&v=a-Video_123#top",
            "https://youtu.be/a-Video_123?si=xyz",
            "https://youtube.com/shorts/a-Video_123",
            "https://www.youtube.com/live/a-Video_123?feature=shared",
            "  youtu.be/a-Video_123\n",
            "www.youtube.com/watch?v=a-Video_123",
            "HTTPS://YOUTU.BE/a-Video_123",
        ] {
            assert_eq!(Linked::read(link), video, "{link}");
        }
        let song = "https://music.youtube.com/watch?v=a-Video_123&si=abc";
        assert_eq!(Linked::read(song), Some(Linked::Song(ID.into())));
    }

    #[test]
    fn anything_else_is_searched_for() {
        for words in [
            "",
            "a song about links",
            ID,
            "see https://youtu.be/a-Video_123",
            "https://youtu.be/a-Video_123 again",
            "https://youtu.be/",
            "https://youtu.be/a-Video_12",
            "https://youtu.be/a-Video_1234",
            "https://youtu.be/a-Video%123",
            "https://www.youtube.com/playlist?list=a-Video_123",
            "https://www.youtube.com/@a-Video_123",
            // Places that only look like it.
            "https://example.com/watch?v=a-Video_123",
            "https://youtube.com@example.com/watch?v=a-Video_123",
            "https://youtube.com.example.com/watch?v=a-Video_123",
            "https://notyoutube.com/watch?v=a-Video_123",
            "https://example.com/?u=https://youtu.be/a-Video_123",
            "file://youtu.be/a-Video_123",
        ] {
            assert_eq!(Linked::read(words), None, "{words}");
        }
    }
}
