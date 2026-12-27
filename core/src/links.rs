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
        let address = Address::read(typed)?;
        let mut parts = address.path.split('/').filter(|part| !part.is_empty());
        let id = match (&*address.host, parts.next()?) {
            ("youtu.be", id) => id,
            (YOUTUBE | MUSIC, "watch") => address.value("v=")?,
            (YOUTUBE | MUSIC, path) if PATHS.contains(&path) => parts.next()?,
            _ => return None,
        };
        if id.len() != 11 || !is_id(id) {
            return None;
        }
        Some(if address.host == MUSIC {
            Self::Song(id.into())
        } else {
            Self::Video(id.into())
        })
    }
}

/// A playlist a link leads to, by its ID. An album is one too.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Listed {
    pub id: String,
    /// Whether it is of songs rather than of videos
    pub music: bool,
}

impl Listed {
    /// The playlist `typed` leads to, read as [`Linked::read`] does. A link to something that plays
    /// within a playlist is one to that alone.
    pub fn read(typed: &str) -> Option<Self> {
        let address = Address::read(typed)?;
        let is_list = matches!(&*address.host, YOUTUBE | MUSIC);
        if !is_list || address.path.trim_matches('/') != "playlist" {
            return None;
        }
        let id = address.value("list=").filter(|id| is_id(id))?;
        // YouTube has the albums and the playlists of YouTube Music as well.
        let is_music = ["OLAK5uy_", "RDCLAK5uy_"]
            .iter()
            .any(|start| id.starts_with(start));
        Some(Self {
            id: id.to_owned(),
            music: is_music || address.host == MUSIC,
        })
    }
}

const YOUTUBE: &str = "youtube.com";
const MUSIC: &str = "music.youtube.com";

fn is_id(id: &str) -> bool {
    let fits = |letter: u8| letter.is_ascii_alphanumeric() || b"-_".contains(&letter);
    !id.is_empty() && id.bytes().all(fits)
}

/// The parts of a link that say where it leads.
struct Address<'a> {
    /// In small letters, without what stands for the kind of the page
    host: String,
    path: &'a str,
    query: &'a str,
}

impl<'a> Address<'a> {
    fn read(typed: &'a str) -> Option<Self> {
        let address = match typed.trim().split_once("://") {
            Some((scheme, rest)) if matches!(&*scheme.to_ascii_lowercase(), "https" | "http") => {
                rest
            }
            Some(_) => return None,
            None => typed.trim(),
        };
        let address = address.split('#').next()?;
        let (place, query) = address.split_once('?').unwrap_or((address, ""));
        let (host, path) = place.trim_start_matches('/').split_once('/')?;
        let host = host.to_ascii_lowercase();
        let host = host.strip_prefix("www.").unwrap_or(&host);
        let host = host.strip_prefix("m.").unwrap_or(host).to_owned();
        Some(Self { host, path, query })
    }

    /// What comes after `name`, such as "v=".
    fn value(&self, name: &str) -> Option<&'a str> {
        self.query
            .split('&')
            .find_map(|value| value.strip_prefix(name))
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

    #[test]
    fn links_to_playlists_are_read() {
        let read = |link| Listed::read(link).map(|list| (list.id, list.music));
        for (link, id, music) in [
            (
                "https://www.youtube.com/playlist?list=PLa-b_1&si=xyz",
                "PLa-b_1",
                false,
            ),
            ("m.youtube.com/playlist?list=PLa-b_1", "PLa-b_1", false),
            (
                "https://music.youtube.com/playlist?list=PLa-b_1",
                "PLa-b_1",
                true,
            ),
            (
                "https://www.youtube.com/playlist?list=OLAK5uy_ab",
                "OLAK5uy_ab",
                true,
            ),
        ] {
            assert_eq!(read(link), Some((id.to_owned(), music)), "{link}");
        }
        for link in [
            // Something that plays, which happens to be in one
            "https://www.youtube.com/watch?v=a-Video_123&list=PLa-b_1",
            "https://youtu.be/a-Video_123?list=PLa-b_1",
            "https://www.youtube.com/playlist",
            "https://www.youtube.com/playlist?list=",
            "https://www.youtube.com/playlist?list=PLa%22b",
            "https://example.com/playlist?list=PLa-b_1",
            "PLa-b_1",
        ] {
            assert_eq!(read(link), None, "{link}");
        }
    }
}
