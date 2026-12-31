//! The keys the app hears, as it shows them: in the tooltips of the buttons that do the same, and in
//! the list of all of them. What they do is in `SomeApp::press_key`.

use crate::language::{TextFn, texts};

/// What Turkish keyboards have where others have the I. Their key for the letter without a dot is the
/// one that arrives as "i".
pub const DOTTED_I: &str = "\u{130}";

/// Keys that do the same, each written as in "Ctrl+F".
pub struct Shortcut {
    pub does: TextFn,
    pub keys: &'static [&'static str],
}

const fn shortcut(does: TextFn, keys: &'static [&'static str]) -> Shortcut {
    Shortcut { does, keys }
}

/// All of them, under what they are for.
pub const SHORTCUTS: [(TextFn, &[Shortcut]); 5] = [
    (
        texts::shortcuts_playing,
        &[
            shortcut(texts::shortcuts_play, &["Space", "K"]),
            shortcut(texts::player_seek_back, &["←", "J"]),
            shortcut(texts::player_seek_forward, &["→", "L"]),
            shortcut(texts::shortcuts_tenth, &["0–9"]),
            shortcut(texts::player_mute, &["M"]),
            shortcut(texts::shortcuts_louder, &["Ctrl+↑"]),
            shortcut(texts::shortcuts_quieter, &["Ctrl+↓"]),
            shortcut(texts::player_shrink, &["I"]),
        ],
    ),
    (
        texts::songs,
        &[
            shortcut(texts::shortcuts_previous_song, &["Ctrl+←"]),
            shortcut(texts::shortcuts_next_song, &["Ctrl+→"]),
            shortcut(texts::shuffle, &["S"]),
            shortcut(texts::shortcuts_repeat, &["R"]),
        ],
    ),
    (
        texts::videos,
        &[
            shortcut(texts::player_full_screen, &["F", "F11"]),
            shortcut(texts::player_subtitles, &["C"]),
            shortcut(texts::shortcuts_previous_chapter, &["Ctrl+←"]),
            shortcut(texts::shortcuts_next_chapter, &["Ctrl+→"]),
            shortcut(texts::shortcuts_louder, &["↑"]),
            shortcut(texts::shortcuts_quieter, &["↓"]),
            shortcut(texts::shortcuts_slower, &["<"]),
            shortcut(texts::shortcuts_faster, &[">"]),
            shortcut(texts::shortcuts_previous_short, &["↑"]),
            shortcut(texts::shortcuts_next_short, &["↓"]),
        ],
    ),
    (
        texts::shortcuts_app,
        &[
            shortcut(texts::tab_search, &["Ctrl+F", "/"]),
            shortcut(texts::shortcuts_tabs, &["Ctrl+1–5"]),
            shortcut(texts::tab_settings, &["Ctrl+,"]),
            shortcut(texts::back, &["Esc", "Alt+←"]),
            shortcut(texts::refresh, &["F5", "Ctrl+R"]),
            shortcut(texts::shortcuts_navigation, &["Ctrl+B"]),
            shortcut(texts::shortcuts_theme, &["D"]),
            shortcut(texts::select_all, &["Ctrl+A"]),
            shortcut(texts::shortcuts, &["?", "F1"]),
        ],
    ),
    (
        texts::tab_tools,
        &[
            shortcut(texts::shortcuts_choose_file, &["Ctrl+O"]),
            shortcut(texts::shortcuts_paste, &["Ctrl+V"]),
            shortcut(texts::shortcuts_save, &["Ctrl+S"]),
            shortcut(texts::media_start_here, &["I"]),
            shortcut(texts::media_end_here, &["O"]),
            shortcut(texts::shortcuts_second_back, &["←"]),
            shortcut(texts::shortcuts_second_forward, &["→"]),
            shortcut(texts::shortcuts_to_start, &["Home"]),
            shortcut(texts::shortcuts_to_end, &["End"]),
        ],
    ),
];

/// What `key` is called on the keyboard.
pub fn name(key: &'static str) -> &'static str {
    if key == "Space" {
        texts::shortcuts_space()
    } else {
        key
    }
}

/// What a button does with the `keys` that do it too, for its tooltip.
pub fn keyed(label: &str, keys: &'static str) -> String {
    let names: Vec<_> = keys.split('+').map(name).collect();
    format!("{label} ({})", names.join("+"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tooltip_says_the_key_in_the_apps_language() {
        assert_eq!(keyed("Next", "Ctrl+→"), "Next (Ctrl+→)");
        assert_eq!(keyed("Play", "Space"), "Play (Space)");
    }
}
