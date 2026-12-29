# The mini player, three ways

An experiment, not part of the app. How little can a small window take while it plays music? The goal was under
10 MB. All three show the cover, and the buttons with the ring while the pointer is over it.

| Folder | What it is |
|---|---|
| `gpui.patch`, and the changes in `desktop/` on this branch | The app's own small window, made leaner in steps |
| `rust/` | A widget from scratch: Rust with nothing but Windows' own functions |
| `cpp/` | The same widget in C++ |
| `measure/` | What measures them, and makes the songs to measure with |
| `results/` | What was measured, with a picture of each |

## The widgets

```sh
cd rust && cargo build --release                 # target/rust/release/some-mini.exe
cpp\build.cmd                                    # target/cpp/some-mini.exe, needs Visual Studio
some-mini.exe [--app <some.exe>] <song>...
```

The corner button opens the song in the app that `--app` names, and does nothing without it. Space plays and
pauses, the arrows seek, and with Ctrl they change the song. Escape does what the corner button does.

They draw with GDI into a layered window, decode with Media Foundation, and hand the sound to WASAPI two seconds
at a time. Nothing wakes up to draw while only the cover shows. They play files, not what is on YouTube.

## The app's window

`SOME_LEAN` says how much of it is on, each number with all before it. `desktop/src/lean.rs` explains them.

```sh
git clone https://github.com/opensome/gpui target/gpui
git -C target/gpui checkout e31d357f39a04684bd5966c95b87f480a602ea6f
git -C target/gpui apply ../../gpui.patch
cd ../../desktop && cargo build --release
SOME_LEAN=6 ./target/release/some.exe --play <song>...
```

## Measuring

```sh
measure\build.cmd
python measure/make_songs.py
python measure/all.py          # every variant twice, about 20 minutes
python measure/collect.py      # puts them together in results/all.csv
```

The player gets a profile of its own and is muted. While it is measured with the pointer over it, the window
comes to the pointer and goes back afterwards. What is measured without the pointer is measured again if it
was over the window.

- **Private working set** is what the Task Manager shows.
- **Working set** also has what is shared with other programs, such as Windows' own libraries.
- **Commit** is what the program asked Windows for and nobody else can use. It doesn't get smaller when Windows
  only moves memory away, so it is the honest one to compare with.

## Fonts

`title.ttf` and `text.ttf` are cut from Google Sans Flex, under the SIL Open Font License 1.1. `icons.ttf` is cut
from Material Symbols, under the Apache License 2.0.

## From the large window to the small one

`measure/switch.py` presses the app's key, and reads from the screen and from the sound of the programs what
happened when. The programs are turned down with `volume.exe` first, not muted, as what is muted can't be recorded.
Medians of ten in ms, from the key to the picture, with the least and the most:

| | small window is there | sound | back in the large window |
|---|---|---|---|
| today's app | 34 (24 to 37) | goes on | 37 (17 to 45) |
| slimmed app | 24 (22 to 38) | goes on | 37 (30 to 40) |
| Rust widget that waits | 34 (25 to 66) | both for 20, jumps by up to 9 | 377 (320 to 476) |
| Rust widget started then | 140 (125 to 471) | both for 17, jumps by up to 12 | 344 (316 to 568) |

The widget is started by `desktop/src/handover.rs`, with `SOME_WIDGET=<some-mini.exe>` and, to have it wait unseen
as soon as a song plays, `SOME_WIDGET_WAITS=1`. Waiting takes 4.3 MB and no CPU. The large app has ended about 200 ms
after the key, or 295 ms if the widget was started then.

The way back starts the app anew: the page is loaded again, and in this experiment the song starts over, 0.7 to 0.8 s
after the key. Only files are handed over, not what is streamed. The computer was in use during some runs.

    python measure/switch.py <name> 10 <some.exe> [--widget] [--env SOME_WIDGET=...]
    python measure/switches.py
