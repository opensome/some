//! The addresses of pictures.

use std::borrow::Cow;

/// Where the picture at `url` is in a size that is enough for `width` and `height`. Google scales the
/// ones whose address ends with `=w120-h120` or `=s88`, which more can follow after a dash.
pub fn sized(url: &str, (width, height): (u32, u32)) -> Cow<'_, str> {
    /// Few sizes, so that a picture is seldom fetched twice.
    const SIDES: [u32; 4] = [120, 226, 544, 1080];
    let number = |option: Option<&str>, letter| -> Option<u32> {
        let number = option?.strip_prefix(letter)?.parse().ok()?;
        (number > 0).then_some(number)
    };
    let enough = |side: u32| {
        let known = SIDES.into_iter().find(|known| *known >= side);
        known.unwrap_or(SIDES[SIDES.len() - 1])
    };
    let Some((start, options)) = url.rsplit_once('=') else {
        return url.into();
    };
    let mut options = options.split('-');
    let first = options.next();
    let size = if number(first, 's').is_some() {
        format!("s{}", enough(width.max(height)))
    } else if let Some(across) = number(first, 'w')
        && let Some(down) = number(options.next(), 'h')
    {
        let across_for_height = (height * across).div_ceil(down);
        let side = enough(width.max(across_for_height));
        format!("w{side}-h{}", (side * down).div_ceil(across))
    } else {
        return url.into();
    };
    let rest = options.map(|option| format!("-{option}"));
    format!("{start}={size}{}", rest.collect::<String>()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn googles_pictures_are_asked_for_in_their_size() {
        let cover = "https://lh3.googleusercontent.com/abc=w120-h120-l90-rj";
        let base = "https://lh3.googleusercontent.com/abc=";
        assert_eq!(sized(cover, (64, 64)), cover);
        assert_eq!(sized(cover, (300, 300)), format!("{base}w544-h544-l90-rj"));
        assert_eq!(
            sized(cover, (2000, 2000)),
            format!("{base}w1080-h1080-l90-rj")
        );
        let banner = format!("{base}w540-h225-p");
        assert_eq!(sized(&banner, (200, 200)), format!("{base}w544-h227-p"));
        let avatar = "https://yt3.ggpht.com/abc=s68-c-k-c0x00ffffff-no-rj";
        assert_eq!(
            sized(avatar, (160, 160)),
            "https://yt3.ggpht.com/abc=s226-c-k-c0x00ffffff-no-rj"
        );
        let video = "https://i.ytimg.com/vi/abc/hq720.jpg?sqp=-oaymw&rs=AOn4";
        assert_eq!(sized(video, (800, 450)), video);
    }
}
