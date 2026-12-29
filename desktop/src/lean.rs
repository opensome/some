//! An experiment: how little the small window can take while a song plays in it. `SOME_LEAN` says how much of
//! it is on, each number with all before it:
//!
//! 1. Nothing is drawn while only the cover shows, and no one is woken up for each frame of the screen.
//! 2. The graphics device is given up meanwhile. GPUI shows the last frame without one.
//! 3. mpv loads less ahead, and tells less often where it is.
//! 4. Pictures that aren't on screen are dropped, and the heaps give back what they hold in reserve.
//! 5. Windows takes the memory that isn't used away at once, rather than when another program needs it.
//! 6. Songs that are files are played with what Windows has, and mpv isn't loaded for them. Without 5.

use std::{sync::LazyLock, time::Duration};

use gpui_kit::{AppContext, Context, Window};
use windows::Win32::System::{
    Com::CoFreeUnusedLibrariesEx,
    Memory::{HEAP_FLAGS, HeapCompact, HeapOptimizeResources, HeapSetInformation},
    ProcessStatus::EmptyWorkingSet,
    Threading::GetCurrentProcess,
};

use crate::{app::SomeApp, pictures, small::Small};

/// How long only the cover has to show before the rest of it is given up.
const SETTLES: Duration = Duration::from_millis(700);

static LEVEL: LazyLock<u8> = LazyLock::new(|| {
    let level = std::env::var("SOME_LEAN").ok();
    level.and_then(|level| level.parse().ok()).unwrap_or(0)
});

/// Whether what `level` stands for is on.
pub fn is_on(level: u8) -> bool {
    *LEVEL >= level
}

/// Has GPUI know, before it starts.
pub fn init() {
    if is_on(1) {
        // SAFETY: no other thread runs yet.
        unsafe { std::env::set_var("GPUI_FRAMES_ON_DEMAND", "1") };
    }
}

/// Whether the window is small and shows nothing but a cover.
pub fn is_bare(app: &SomeApp, window: &Window) -> bool {
    let reached = window.is_window_active() && window.last_input_was_keyboard();
    app.small == Some(Small::Music) && !window.is_window_hovered() && !reached
}

/// Gives up what the window doesn't need once it has shown nothing but the cover for a moment. Called
/// each time it is drawn: whatever is new is drawn first.
pub fn settle(app: &mut SomeApp, window: &Window, cx: &mut Context<SomeApp>) {
    let bare = is_bare(app, window);
    if let Some(player) = &app.deck.player {
        player.watch(!bare);
    }
    app.settling = (is_on(2) && bare).then(|| {
        let window = app.window;
        cx.spawn(async move |app, cx| {
            cx.background_executor().timer(SETTLES).await;
            let bare = cx.update_window(window, |_, window, cx| {
                app.update(cx, |app, _| is_bare(app, window))
            });
            if !matches!(bare, Ok(Ok(true))) {
                return;
            }
            if is_on(4) {
                _ = app.update(cx, |_, cx| pictures::drop_unseen(cx));
            }
            let rests = cx.update(|cx| cx.rest());
            log::info!("the small window rests: {rests}");
            if is_on(4) {
                // The thread of the frames gives up its part of the device a moment later, and what a
                // song needs only to start is let go of in the seconds after.
                for rest in [SETTLES, Duration::from_secs(4)] {
                    cx.background_executor().timer(rest).await;
                    give_back();
                }
            }
        })
    });
}

/// Has the heaps give back what they only keep for later.
fn give_back() {
    // SAFETY: without a heap it is for all of them, and it takes a version and no flags.
    unsafe {
        CoFreeUnusedLibrariesEx(0, None);
        let how = [1u32, 0];
        let what = HeapOptimizeResources;
        _ = HeapSetInformation(None, what, Some(how.as_ptr().cast()), size_of_val(&how));
        for heap in heaps() {
            HeapCompact(heap, HEAP_FLAGS(0));
        }
        if *LEVEL == 5 {
            _ = EmptyWorkingSet(GetCurrentProcess());
        }
    }
}

/// All heaps of the process, those of its libraries too.
fn heaps() -> Vec<windows::Win32::Foundation::HANDLE> {
    let mut heaps = vec![Default::default(); 64];
    // SAFETY: it writes as many as there is room for, and says how many there are.
    let count = unsafe { windows::Win32::System::Memory::GetProcessHeaps(&mut heaps) } as usize;
    heaps.truncate(count);
    heaps
}
