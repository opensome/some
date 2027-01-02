# Decisions

What was decided while bringing the mobile app's features to the desktop, and why. The newest is at
the end of its section.

## Structure

- **Our own YouTube and YouTube Music access, in `core/` (`some-core`).** No YouTube library is
  a dependency. The crate knows nothing of the interface, so it can move to a repository of its own.
- **The core's calls block.** They run on threads made for waiting (`blocking::unblock`), never on the
  interface's. It keeps the core free of an async runtime, which GPUI would not share anyway.
- **HTTP with `ureq` over Windows' own TLS.** `ureq` is small and blocking. With Windows' TLS no C
  library has to be built, and the certificates Windows trusts are trusted.
- **Tests read recorded answers** in `core/tests/data`, cut down to what is read and without
  anything about who asked. Tests that ask YouTube itself are ignored by default:
  `cargo test -p some-core -- --ignored` runs them.
- **A page asks for its list by drawing it.** `Feeds` answers with what is there and asks for the rest
  after the frame, in one place for every page. Lists stay for half an hour, so going back is instant.
- **Everything outside the app is behind the `Source` trait.** Tests and screenshots run on made-up
  content and never ask YouTube. `sample.rs` is there for them only; the app itself is to end up without it.
- **What the user keeps is in the [library of the core](../../docs/core.md)**, `library.db`, which the phone has
  too. The app has all of it in memory, where pages read it, and a thread of its own writes each change.
- **What only this computer needs is one JSON file each**: settings, past searches, how lists are shown.
  They are replaced as a whole, so a crash can't leave half a file.
- **The font of the icons has only those that are drawn.** With all of them it takes 15 MB in the program and
  5 MB in the installer, now half a megabyte. `symbols/` stands in for the package with the whole font through
  `[patch.crates-io]`, so neither the library of the icons nor that of the components had to be forked. All
  four axes are kept, as the components may ask for any weight and size. Tests fail when the font lacks an
  icon, when the components were updated, and when the whole font is back.
- **Pictures are decoded at the size they are drawn in**, away from the interface's thread, and only
  while something draws them.

## Log

- **What goes wrong is written to `%LOCALAPPDATA%\Some\logs\some.log`.** Started from the Start menu the app
  has no terminal, so nobody could say afterwards why something failed. The folder is the one that
  stays on the computer, and Zed, which is made with GPUI too, has its log in the same place.
- **It holds up to 1 MB, and one older file stays**, `some.old.log`. It goes on from run to run, and each
  line is written at once, so that a crash leaves its reason. Panics are written too.
- **It is made to be shown to others.** Addresses are cut after their host, since YouTube's hold the user's
  own, the user's folder is `~`, and what was searched for isn't named. Nothing is sent anywhere.
- **No logging library.** All this takes is a file and a rule for when it is full.

## Playback

- **The `VISIONOS` client's HLS address plays everything.** It needs no JavaScript and no PO token.
  Direct `googlevideo.com` addresses stop with 403 after the first megabytes without a PO token.
- **When YouTube takes the app for a bot, it waits and asks again** instead of going on to the next song. Of
  120 requests 5 were refused this way, and the same songs came when they were asked for again. Going on
  ran through a whole queue in seconds.
- **mpv gets a list with one quality and one sound track**, written by us from YouTube's main list.
  With the main list mpv probes every quality, which took 9 to 19 s before the first frame.
- **A dubbed video plays in its original sound** unless another is picked. YouTube's list marks no track
  as the default for these, so the core reads which one is the original from its name.
- **The stream and what surrounds it are two requests.** The stream is all that playing needs. The
  channel, views, date, and chapters come from a second, slower one that runs beside it.
- **libmpv is loaded when it is first needed**, from beside the program. Linking against it would keep
  the whole app from starting without it. It is 47 MB, so it isn't in the repository:
  `scripts/get-libmpv.ps1` fetches it.
- **libmpv is our own build**, from [opensome/libmpv](https://github.com/opensome/libmpv), with only what the
  app uses. The ready-made one took 118 MB and didn't start without the Vulkan loader, though nothing here is
  drawn with Vulkan. Ours has no scripts, so mpv doesn't know the options that turn them off, and nothing
  plays if one is set.
- **The script names one build and its hash**, not the latest. A build can pass its own test and still play
  badly: one stuttered whenever the picture left a border. So a new one is tried in the app first, with 4K at
  60 frames a second, borders around the picture, another quality while it plays, and a live stream.
- **mpv runs on a thread of its own** and is only sent commands it answers later. The interface never
  waits for it. A frame is handed to the window once the graphics card has finished it; the window
  would wait for the card otherwise.
- **The list goes to mpv as text (`memory://`)**, so no file is written for each video. FFmpeg doesn't
  recognize an HLS list without a name, so its format is named. Without that mpv takes it for a playlist
  and plays the picture without the sound.
- **The picture is drawn as large as the player is**, in the screen's pixels, and not at all while
  nobody sees it. While the window's size changes the last size is stretched for a moment.
- **Auto picks the sharpest quality the connection carries**, by YouTube's peak rate and what came in
  lately, and nothing sharper than the screen shows. It goes down when the video runs out twice or
  waits for six seconds. It goes up only from below 720p, since what was loaded is loaded again.
- **Another quality takes over once it has loaded**, as on the phone. mpv stops for whatever it opens,
  for two to five seconds, and also if the quality is added as a track. So `stage.rs` opens it in a
  second mpv, paused and as far ahead as the connection needs to load it. Once the first gets there the
  second goes on, and the first one ends. For that time both load, and memory is needed twice. If there
  is nothing to play on with, or the other isn't there after 30 seconds, it is opened in place.
- **Two openings of a live stream are told apart by when each began**, since mpv counts from there. If
  that says they are more than 30 seconds apart, the clocks don't belong together, and it is opened in
  place.
- **Shaders are kept in the folder for caches.** Each mpv would compile them anew, for a fifth of a
  second in which the picture stands still.
- **It goes on by itself after the connection broke off**, up to six times with longer and longer
  waits. FFmpeg skips the parts it can't get and would show the end, so the player notes where parts
  are missing, and the video is opened again once it gets there.
- **SponsorBlock never learns which video plays.** It gets the first four characters of a hash of the
  ID and answers with every video that has them. Parts that touch are skipped at once, and a part the user
  goes into plays, as on the phone.
- **The parts it marks have SponsorBlock's own colors on the seek bar**, not the theme's: green for sponsors,
  yellow for self-promotion, and purple for reminders. Who uses it knows them, and they tell the kinds apart.
- **Where videos were left is kept for the last 200**, as on the phone: from five seconds on, and not
  for live streams, Shorts, or what was played to its end.
- **Music has a player of its own**, which mpv gives no picture to. A song's sound is one media list of
  its HLS address, which goes to mpv as it is. Those addresses are kept for five hours, and the next
  song's is asked for while one plays, so that it starts at once.
- **A song without a length gets it from the player.** The shelves of YouTube Music don't say it, so the queue
  and the liked songs would have none for a song from there.
- **A song brings its radio, a list brings itself.** From search and shelves YouTube Music's radio
  follows the song, and more of it once three songs are left. From an album, a playlist, or the library
  the rest of that list follows. A list starts with its first part while the others join, up to 200
  songs. Shuffled from its start it is loaded whole first, or only its beginning would be shuffled.
- **On an artist's page a music video opens as a video**, as in a search and as on the phone. Whoever only
  wants to listen has the songs.
- **A link that is pasted where one searches plays at once**, without Enter: one of YouTube Music as a song,
  any other as a video. Only links to what plays count, as on the phone. The rest is searched for.
- **A song that isn't available is passed**, with a message. A broken connection is waited for as with
  videos.
- **Shuffling keeps the current song first.** On the phone the player's own order decides, and songs
  can end up behind the current one.
- **An album is known by its playlist's ID**, not its page's. The queue of that playlist is its page,
  and the same ID makes the link that is shared.
- **Every list is asked for with a `Query`**, also to be played or queued as a whole (`gather.rs`). What
  its page has loaded is taken over from there, and the rest joins what plays.
- **What can be done with items is in `actions.rs`**, once for menus, buttons, and selections.
- **The texts the phone has too are in `../i18n/`, the others in `i18n/`**: see
  [The texts of the apps](../../docs/i18n.md). `build/texts.rs` writes a function from each, so the
  compiler finds a text that isn't there, one that gets the wrong values, and one nothing uses.
- **A file's info is what people look for**: its name, size, length, resolution or bitrate, folder, and the day
  it was added. Codecs, channels, and the like are left to other programs, and a song's tags to the tool
  that edits them. It is read once it is asked for, by `about_file.rs`.
- **What is kept says nothing that changes by the day.** A liked video is kept without its views and its
  age, which would be wrong soon, and playlists hold songs and videos whole, so they show without a
  network.
- **mpv cuts a video off that fills the window**, rather than GPUI drawing a larger one, so that
  subtitles stay in sight. A pinch on a touchpad does it, as on the phone's screen, and so does the wheel
  with Ctrl held, since most mice can't pinch. On its page a video is always there as a whole.
- **A click on what plays pauses it**, on a video and on a song's cover, and two on a video fill the screen, as
  on YouTube. There is no dragging to the next song as on the phone: nobody looks for that with a mouse, and on a
  touchpad it would happen by accident.
- **A video on the full screen has nothing over it while the pointer rests.** Its title, the controls, and
  the pointer go together after three seconds, and come back together once it moves. The window's own
  bar isn't there at all, as in other players: Escape, F, and two buttons lead back. GPUI can't hide the
  pointer, so `system.rs` asks Windows to.
- **Windows' media controls stand in for the phone's notification of what plays.** GPUI has nothing for
  them, so `controls.rs` asks Windows for those of the window. Like there, only songs have a button for
  the next and the previous one.

## Layout

- **Every tab keeps the pages that are open over it**, and where they are scrolled, as Android's
  navigation does. A press on the open tab leads to its first page, another one to that page's top. What
  the rail's shortcuts open belongs to no tab, or Home would lead to a channel picked there.
- **The window's width decides how the rail and the queue show.** The rail is wide from 1200 dp on. It
  never lies over the page: opened in a narrower window it takes room from the page, and closes with the
  next change of its size class. The queue closes when the window gets too narrow to have it beside the
  page, and comes back with the room. It can still be opened over the page there by its button.
- **Every page fills the window's width**, also settings and forms, which Material, Windows, and GNOME would
  rather keep to about 1000 pixels. With all pages alike, titles and content stay in place from one to the
  next. In a maximized window at 1536 dp a setting's row is about 1000 dp wide, as Windows' own. At 2560 dp it
  is twice that, with its name far from its switch: if that turns out to be a nuisance, a limit for such
  windows alone is the way.
- **A page about one thing has its cover, words, and buttons at its side, or centred over its list** as on
  the phone. All of its buttons are together. Play all has a row of its own where its label, which is
  longer in Turkish, would leave the others no room.
- **What stands in for a page's content is in the middle of the room that is left**: that there is none,
  that it couldn't be loaded, or that it is on its way. `scroll_page` makes what it holds as high as the
  page for that, so whatever lies between the two has to grow too.
- **The selection's toolbar floats over the page's foot**, unlike the phone's at the top. Pages have no
  bar there that it could stand in for, so it lay over the first items and the cover.
- **Chapters are in one place at a time**: beside the video from 860 dp on, where the chapter's name opens
  and closes them, and over the video in a narrower window and on the full screen.
- **A button that is only an icon has its name in a tooltip.** One with a label has none, which would only
  say it again.
- **The interface is laid out from left to right in every language.** GPUI Kit follows Windows' language, and in
  Arabic or Hebrew put every text at the right while icons and pages stayed. `main.rs` holds it until the pages
  can be mirrored too.

- **A list goes by the name YouTube gives it**: course, podcast, album, or playlist, with lessons and
  episodes counted as such. Its page is the same for all of them.
- **Shorts stand in a row of their own among all results of a search**, as on YouTube, if there are five or
  more in a place. Fewer stay cards between the others, since a row would be mostly empty.
- **An artist's shelf offers all of it only where YouTube Music shows that without an account.** For live
  performances and the artist's own playlists it answers with an empty page, so these have no button.

## Colors

- **The app's colors come from the wallpaper**, as on the phone, or are its own green, or none at all. More were
  tried, but in the dark theme most of the window is nearly black, and those next to each other looked the same.
- **The color is found with Google's own code**, `src/wallpaper/source_color.rs`, ported from Material Color
  Utilities, as there is no official one in Rust. The library makes the scheme from it, in Material's calm style,
  Tonal Spot. In the livelier one what is picked takes another hue than the color that was chosen.
- **Windows says when the wallpaper changes through the registry.** Its message for that doesn't come when the
  shell sets the wallpaper. The function is documented, the place where Windows keeps the setting is not: if it
  moves, the colors only follow the next time the app is opened.
- **Monochrome is on black in the dark theme**, for OLED screens, rather than with a switch of its own. What lies
  on the page and around it is nearly black, so that they can be told apart. It isn't called black, which it
  isn't in the light theme.

## Small window

- **It is the app's own window, shrunk to what plays**, over all other windows and with nothing else in it.
  A second one would need its own copy of what is drawn, and a video would have to move over to it. It
  comes back as it was before, also maximized.
- **Windows is asked for what GPUI doesn't have**, without a change to our fork: `frame.rs` hears Windows'
  questions about the size before GPUI does. So the window keeps its shape and its limits, stays on top, and
  isn't maximized when it is dragged to an edge.
- **Its size changes between two tasks, together with what it shows.** Windows asks the window back at once,
  which GPUI can't answer while it does something else.
- **Only the picture grows with it.** Its buttons keep their size and show while the pointer is over it, or
  while the keyboard is used in it. Whatever isn't a button drags it.
- **It goes with what plays**: opening a video while it shows music gives it the shape of a video.
- **It comes back where it was left, and as large**, for music and for videos each, which are of different
  shapes. All of it is put on the screen, should that be another one by then. The first time it goes to the
  corner at the bottom right.
- **Dragged close to an edge of the screen, it stands beside it**, as far away as it is the first time, and so
  into the corners. It does so too when up to half of it is over the edge, as it is easily thrown too far.
  Everywhere else it stays where it is left. There is no menu and no shortcut for that: it comes back to its
  place, so it is seldom moved.
- **It grows back when another device asks for something**, as it has no room for the question, and when a
  Short is opened, which has no small window.
- **A video keeps its quality in it.** mpv draws it as small as it shows, which with a 1080p video halved
  the processor's work and took a third off that of the graphics card. Decoding stays the same. A lower
  quality would save that too, but would have to be loaded anew each time the window grows or shrinks.

## Keyboard

- **The keys are those people know from elsewhere.** What plays has YouTube's: Space and K, J and L, the digits
  for the tenths, C, F, I, `<` and `>` for the speed, and Ctrl+Left and Ctrl+Right for the chapters. For songs
  these are the ones before and after, as in Apple Music, and S and R shuffle and repeat, as in YouTube Music.
  Left and Right go by 10 seconds in music as in a video, like the buttons. F11 is Windows' own key for the
  full screen, and Ctrl with a number opens a tab as in browsers.
- **Ctrl+, opens the settings and F1 the list of keys**, as in most apps on Windows, beside Ctrl+5 and `?`.
- **Only what the app has a button for has a key**, so there is none for going on by one frame. Liking has none
  yet, since every app has another: `+` in YouTube Music, Alt+Shift+B in Spotify.
- **Ctrl+B shows and hides the navigation's names**, as it does the side bar of VS Code. It makes text bold
  elsewhere, of which there is none here.
- **D switches between light and dark.** No app has a key for it that everybody knows, so it is a single letter like
  the others here. Ctrl+D is Windows' key for deleting and browsers' for bookmarks. It leaves the system's theme
  for the one that isn't seen, and the way back to that is in Settings.
- **`?` lists them all**, as on YouTube, and so does Settings, since a key alone is never the only way to
  something. The tooltip of a button names its key too. `src/keys.rs` has the list, and what the keys do
  is in `SomeApp::press_key`: a change goes into both.
- **There is no setting for them.**
- **The app has a volume of its own**, as other players do: Windows' keys turn everything down, and its mixer is
  far away. It is one for all that plays and is kept. M mutes, Up and Down turn it over an open video by 5%, as
  on YouTube, and Ctrl with them always, as in Apple Music, since they turn the Shorts. Every player has a button
  for it, the preview of the media tools too, and a slider where there is room. That it was muted isn't kept:
  the app would start silent.
- **A new speed or volume shows over the video for a moment**, as the controls may be hidden. The keys for the
  speed only work where the video is seen.
- **C shows the subtitles that showed last**, or those in the app's language, or else the first.
- **Ctrl+2 leads to the search field on a wide window**, which has no tab for it. The numbers stay the same at
  every size of the window that way.
- **Single keys do nothing while something is typed or asked.** Those with Ctrl leave a text what it uses them
  for, such as Ctrl+Right for the next word. AltGr isn't Ctrl, though Windows says so: it types.
- **The I of a Turkish keyboard is two keys**, and both work. The one with the dot doesn't arrive as an "i".
- **The arrows go through the searches under the field**, past ones and suggestions, and Enter searches for the one
  they are on. The text stays as it was typed, so going past either end of the list leads back to it. Page Up and
  Page Down go by five, as in Firefox's address bar. `?` doesn't list them: every list under a field has them.
- **A key that is held down counts once**, so that the window doesn't flicker between small and large, other than
  the arrows, which go on.
- **What is clicked doesn't keep the keyboard.** GPUI leaves the focus on it, so after a click on a song Space
  started that song over instead of pausing it, and no single key did anything until a click on nothing.
  Now the keys go back to the app once the button is let go of. What Tab leads to keeps them, as do a
  text, a menu, a dialog, and an end of a part on the timeline, which the arrows move.

## Files on the computer

- **They are looked for in the folders of Windows' Music and Videos libraries, in the user's own Music
  and Videos folders, and in Downloads.** The phone asks Android's index of media for all there is, which
  Windows has nothing like. Whoever keeps media elsewhere adds the folder to the library in the Explorer.
  A library can be without the user's own folder, or name only one that is gone, so that one is always
  looked through.
- **They are looked for again when the library is opened or the window is come back to**, and only files
  that changed are read again. What they say is kept in the folder for caches.
- **`lofty` reads what songs say, and Windows what videos say.** Windows gives a wrong length for MP3
  files with a cover in them, and it takes longer. It is asked about the few songs `lofty` can't read.
- **Thumbnails of videos come from Windows**, which keeps them for the Explorer too. mpv makes those it
  can't: it has nothing for HEVC until that is installed from the Store.
- **Only subtitles inside a video are offered**, not files beside it, as on the phone.
- **Windows' copy of ICU names languages, writes numbers and ages, and tells one from many**, since it can
  do so in the app's language, which may be another than Windows'. Android does it with the same library,
  so both apps say the same.
- **Files that are only in OneDrive show by their name.** Reading them would download them.
- **One Some is open at a time.** The Explorer starts the app once for each file that is opened with it, so
  a second one hands its files over a named pipe to the first, which comes to the front, and ends. Files that
  come within a fifth of a second of each other were picked together, and play in the order of their names.
  A debug build has a pipe of its own, so it can be open beside the installed app.
- **It can be started with a link instead**, which goes the same way. One to something that plays does so, as
  when it is pasted, and one to a playlist or an album opens its page, where one sees what it is before
  playing it. YouTube Music doesn't say with the songs what a list is called, so YouTube is asked for that
  first. Browsers don't offer the app for links: on Windows a website has to name the apps that may take its.
- **The installer registers what the app plays**, for "Open with" and Windows' own page of default apps. What
  files are opened with stays as it was: only the user can change that. A test compares the installer's list
  with the one in `files.rs`.
- **A deleted file is gone from every list too**, and isn't in the recycle bin, as the dialog says. The
  phone deletes for good as well.

- **Sharing a file puts it on the clipboard**, from where it can be pasted into a folder, a mail, or a
  chat. GPUI's clipboard leaves files out on Windows, so `system.rs` hands them to Windows itself.

## Downloads

- **They come through the same HLS streams as for playing.** The addresses of whole files that the phone
  uses break off after the first megabyte without a token that only a browser can make.
- **The app writes the MP4 files itself.** The streams have H.264 in MPEG-TS, VP9 in pieces of MP4, and AAC
  with ADTS headers, and all only need another wrapping, which `mp4.rs` and `segments.rs` in `some-core` do. ffmpeg would
  add tens of megabytes to the app, and mpv can only record what it plays.
- **Videos are saved in up to 1080p unless more is asked for**, as on the phone: up to there YouTube has
  H.264, which Windows' own player and the thumbnails in the Explorer can read. Above that it only has VP9.
- **A quality is set once in Settings, or asked for with each video.** The dialog waits for what the video
  has, with the size of each. For several videos at once nothing is looked up: it offers every quality, and
  each video is saved in the best one it has up to there. Music has nothing to pick, as YouTube's only
  other sound is worse and saves some 2 MB a song.
- **Every list of qualities has all of them**, from 2160p to 144p, and names them alike (`words::quality`).
- **Five parts of a stream are fetched at once, and three downloads.** A part is asked for again for half
  a minute, and if its address has expired the stream is asked for anew, up to three times, and goes on
  where it was.
- **They go where Windows saves to its Music and Videos libraries**, so that they show up in the
  library. They are put together in the folder for caches and only moved there once they are whole.
- **They go on without a window, as those of the downloader do**, and after a crash or a restart once the app is
  opened. `saver.rs` writes down what there is to save and keeps the parts that have come, in `downloads/youtube`
  in the local folder of the app's data, so nothing is fetched twice.
- **A file is only written once all its parts are there**, and each part is deleted as soon as it is written, so that no
  room is needed twice. One that is being written when the app closes gets a few seconds to be finished.
- **What was saved stays on the page of the downloader** until it is taken off, beside what came from links, as that is
  what a notification leads to. Only its place is written down, in `done.json`.
- **They aren't handed to the downloader itself.** That fetches what one address leads to, while those of YouTube
  expire and have to be asked for anew, and a song gets its tags and its cover. The two only share the lock that says
  which process has the downloads, the notifications, and [the program without a window](../../docs/downloader.md#without-a-window).
- **A lost connection is waited for**, however long that takes. If YouTube takes the app for a bot, it is asked four more
  times within two minutes, as that passes. Everything else fails at once.
- **The rings on covers and on the video's page stand in for the phone's notification**, and "Cancel
  download" in the menus for its button.

## File transfer

- **The computer is on the network from the first time the tool is opened**, and from then on while the
  app is open. The identity it has there, `nearby.json`, says that it was. Windows' firewall asks about an
  app that listens, which would be out of place before anybody wanted it.
- **The identity is in the local folder of the app's data**, not in the one that follows the user to other
  computers: two computers with the same one would take each other for themselves.
- **What comes is put together in the folder for downloads' parts** and moved to its place once it is whole,
  so nothing broken off is ever seen there. A name that is taken gets a number.
- **Music and videos go where downloads go**, and everything else to Windows' Downloads folder.
- **The taskbar's button flashes when files are offered** while another window is in front. Windows'
  notifications are only for what happens without a window.
- **Escape declines what is offered**, as the dialog's own cancel. Enter accepts nothing by itself.

## Downloader

How it works, with the browser extension, is in [Downloader](../../docs/downloader.md#decisions). Here is what only
concerns the app.

- **The computer stays awake while something is downloaded**, also from YouTube, though its screen may turn off.
- **The app only comes to the front when it has to ask something**: what of a video from a pasted link, if Settings says
  to ask. One from the browser just begins, even if the app is closed: see
  [Without a window](../../docs/downloader.md#without-a-window).
- **A pasted link waits in the field** for Enter or the button, whether the field had the keyboard or not.
- **A pressed row opens what was downloaded.** Clearing the finished ones leaves the files where they are.

## Command line

`some` does from a terminal what the app does, whether that is open or not.

- **It has what the app does that ends by itself**: downloading, searching for that, sending and receiving, the
  media tools, and identifying a song. Playing needs a window, so `open` and `play` hand that to the app, and the
  library and settings stay there. There is nothing the app doesn't have, such as other formats, and no
  completions, for which PowerShell's profile would have to be changed.
- **It is a program of its own**, in `cli/`, that uses the core, does one thing, and ends. Nothing stays in
  the background. The app is made for a window: Windows gives such a program no terminal to write to.
- **It is `some-cli.exe` when it is built and `bin\some.exe` where it is installed.** The installer adds that
  folder, which has nothing else in it, to the user's path, and takes only that out again. Both programs
  have one version, and a release bumps both.
- **`open` starts the app with files or a link and ends**, as `code` and `zed` do. If the app is open, that one
  takes it from there, as with a file from the Explorer, and without anything it only comes to the front. It
  doesn't wait for the app: nothing is brought back from it, as a text is from an editor.
- **`play` gives what it starts the window it is for**: a video the whole screen, and music the small window,
  which leaves the terminal in sight. `open` leaves the window as it is, and only shows a playlist or an album,
  which `play` starts. Whether it is a video or music is told by the file or the link, so nobody has to say it.
  The app gets `--play` before the rest, over the same pipe.
- **`play` takes a name too**, and plays the first song that YouTube Music finds, or with `--video` the first
  video that YouTube does. It says which one, since something is found for almost anything. `some` looks for it
  itself, so that the terminal says if there is no answer, and the app gets a link as always. A name isn't
  looked for on this computer: YouTube Music forgives typing errors, which we would have to do ourselves.
  Beside a file or a link `--video` changes nothing, and is only refused if that is music.
- **`play` alone picks a song**: any that the user likes, and its radio after it rather than the others that are
  liked, so that something new comes up too. If none is liked yet, it is any song of YouTube Music's home page.
  The app picks it, since the library is there, so the terminal doesn't say which one. A file has no radio, so
  files are only picked if nothing else is liked, and then all of them play in a random order. There is no such
  thing for videos: one that comes unasked over the whole screen is rarely what somebody wants.
- **What looks like a file is never looked for online**: with the ending of a song, a video, or a picture, with a
  backslash, or if it is there. Otherwise a mistake in the name of a file would play something else. A slash
  says nothing, as names have them too.
- **Started by `play`, the app opens in that window at once**, and shows there that it is loading. It isn't kept
  back until the song is there, as the command would seem to do nothing. GPUI first shows a window as large as
  it was made, so Windows keeps it from the user's eyes until it has its size. It is told how small the window can
  be before it shows it: a moment later it makes one larger that is smaller than it could be then. If nothing
  plays, it becomes the large window, as the small one has no room to say why.
- **What the app can't open is said in the terminal**, before the app is started: a file that isn't there or
  is something else, and a link that leads elsewhere. A link is opened alone, since a list of them is what
  playlists are for.
- **The app keeps nothing of the terminal's.** It would hold what `open` writes to, and whoever reads that would
  wait until the app is closed, and the folder one is in, which nobody could delete then.
- **What both programs need of Windows is in files that `cli/` takes in by their path**, such as
  `src/computer.rs` and `src/files.rs`. They know nothing of the interface. What a link leads to, and how
  something is saved, is in the core.
- **Downloads go where the app's go**, rather than to the folder one is in: the library shows them then, and
  a terminal opens in the user's folder, where nobody wants them. `--dir .` is the folder one is in. A video
  has the quality that is set in the app, whose settings are only read.
- **A link to YouTube Music is saved as music and any other as a video**, unless `--music` is there. An album is
  always music. `--quality 720` takes the place of what is set in the app for once.
- **A link to a playlist or an album downloads all of it**, one after the other, since each is fetched in five
  parts at once already. One to a video within a playlist is only that video, which is what is on the screen it
  was copied from. A mix has no end, so it is refused.
- **A link to any other site downloads what it leads to**, as the app's page for that does, in this terminal and not in
  the app: the command says when it is done and where the file is, for scripts too. A link to a page of YouTube that is
  neither is refused as before. See [Downloader](../../docs/downloader.md#in-the-terminal).
- **What is there already isn't downloaded again**, unlike in the app, which adds a number: a playlist that was
  stopped goes on where it was when the same line is run again, as with yt-dlp. It goes by the name of the
  file, and the path is given all the same.
- **`search` finds what to download**, since a link otherwise means going to a browser first. In a terminal it
  shows a table and asks for the numbers of what to download. Otherwise it gives a line for each, with tabs
  between its parts and nothing cut, as GitHub's `gh` does.
- **`--json` is there where the answer is a list or a table.** It is one line, and only in the letters of ASCII:
  PowerShell reads what a program writes in the old code page of the terminal, which spoils all others.
- **The device to send to is `--to` its name, or is asked for.** Where nobody can answer, as in a script, the
  names that were found are said instead. It never sends to the only one there is by itself: that may be
  somebody else's.
- **`receive` takes one thing and ends**, as croc does. It shows what is offered and asks, and `--yes` takes it
  unseen; where nobody can be asked, it wants that said before it waits. Files go where the app's go, a text to
  the standard output. What somebody else has written can't move the cursor or color anything.
- **`devices` ends once no other one was found for three seconds.** Asking every address of the network takes
  twelve, which it only does while there is nobody.
- **`cut`, `extract-sound`, and `remove-sound` are the tools of the app**, with the same rules and names for the
  new files. `extract-audio` and `remove-audio` are understood, too, as other programs call it so. Where a
  video starts earlier than was asked, that is said, as the app shows it on its timeline.
- **`tags` shows what songs say and corrects it**, as the app's page for that, but in several files at once: an
  album is set for all of its songs with one line. What goes is named with `--remove`, since the old PowerShell
  leaves an empty text such as `--title ""` out, and the next word would become the title.
- **`identify` listens through the microphone**, as the app does, and asks whether to download the song.
- **Several files are worked on one after the other**, and one that fails doesn't keep the rest from being done.
- **It is another device on the network than the app**, with an identity of its own in the folder `terminal`.
  With the app's, a paired phone could turn to it for syncing, and the app would be lost to others once it
  ends. The others see it as "Windows terminal" under the same name. It refuses whatever is offered to it unless
  it was told to receive, and leaves the app on the same computer out.
- **Results go to the standard output and all else to the error output**: `download` only gives the paths of what
  it saved, one on each line, for another program to read. Progress is only drawn in a terminal.
- **It ends with 0 if all went well, 1 if something didn't, 2 if it was called wrongly, and 130 after Ctrl+C**,
  as other programs do. If one link of several fails, the others are still saved. Ctrl+C leaves nothing
  behind and tells the other device. A second one doesn't wait for that.
- **`*.jpg` is filled in by the program**, since the terminals of Windows leave that to it.
- **It only speaks English**, as the tools beside it in a terminal do, and scripts can rely on what it says.
  Its texts are in its code.
- **`clap` reads the arguments and `indicatif` draws the progress.** Help, suggestions for typing errors, and
  bars that fit the terminal's width come with them. The advice followed is that of
  [clig.dev](https://clig.dev).

## Media tools

What the tools do and how their pages work is in [Media tools](../../docs/media-tools.md#on-the-screen). Here is
what only concerns Windows.

- **Frames for the timeline come from mpv**, one player that jumps through the file and draws small pictures,
  so there is no second decoder. How loud a song is comes from it, too, played as fast as it can be.
- **On the pages of the first three tools single keys belong to the file**: Space plays, the arrows go a second
  on or back, and I and O start and end the part, as in many editors. They do nothing while something is typed.
- **In a low window the timeline is beside the pane with the fields** rather than under it, so that the video,
  the timeline, and Save are seen at once.
- **A corrected song takes the old one's place with `ReplaceFileW`.** The file keeps its age, by which the library
  is sorted, and its permissions. mpv reads on from the old one, which Windows deletes once it is let go of.
- **Save is always there, and only pressed once something was changed**, so the page never jumps.

## Screen recorder

- **Windows does all of it**: `Windows.Graphics.Capture` gives the pictures, WASAPI the sound, and Media
  Foundation makes the video. mpv's library has encoders too, but can't hear what the computer plays, nor leave
  out a pause, and the pictures would have to leave the graphics card for it.
- **The first encoder that works is taken**, without a question: that of the card that shows the screen, which
  the pictures don't leave; that of any other card; and Windows' own, on the processor, with 30 pictures a second
  instead of 60 and at most 1920 pixels a side. A card can have a decoder and no encoder, and one that is
  listed can still fail. So each has to make a few pictures into a file first, while the user gets ready.
- **It aims at a quality rather than a size.** A screen that stands still takes next to nothing, and a film as much
  as it needs. Encoders that only know a bit rate get one.
- **There are no settings for any of that.** The user chooses what is recorded and what is heard.
- **What the apps play is recorded, not what the speakers get.** On many computers that has the volume in it,
  and a recording with the volume at 2% was as good as silent. Windows gives all but the sound of one process,
  so it is asked for all but one that doesn't exist. Where that isn't there, it is what the speakers get.
- **With a window, all of the computer's sound is recorded, too.**
- **Everything is counted in samples of sound since the start**, pictures as well. So both leave out the same
  pauses and can't drift apart. Windows gives no sound while nothing plays, and no picture while nothing changes:
  the first is silence, and the last picture is repeated.
- **The size stays that of the start.** A window that gets another one is put in the middle, as large as it fits.
- **It is written in parts that play by themselves**, right where it will be, so what there is stays when the
  app or the computer fails. In the end it is made an ordinary MP4 without being encoded again, unless the app
  is being closed or there is no room.
- **It ends by itself** when the window is closed, and before the drive is full.
- **While it records, the app is a small bar**, the [small window](#small-window) with another shape. Windows
  keeps it out of what is recorded (`WDA_EXCLUDEFROMCAPTURE`), and the app also out of the picture of the screen
  on the page. It doesn't grow before the recording is over, whatever is played or asked.
- **The list is what is in the folder**, `Screen recordings` among the user's videos. Nothing else is kept of
  them.
- **The yellow line that Windows draws around what is recorded is gone where it can be.** It is never in the
  video. Windows 10 always has it, and Windows 11 where "Screenshot borders" is off for apps in its privacy
  settings.

## Microphone

- **It is heard as it is (`AUDCLNT_STREAMOPTIONS_RAW`).** The noise suppression many drivers have takes
  music for noise: with it a song in the room came out as near silence, and nothing was recognized.
- **WASAPI is used directly**, and turns the sound into what the fingerprint needs, 16 kHz in mono, so
  no library for sound is added for it.
- **It is open only while the dialog listens.** Closing the dialog lets go of it at once.

## Syncing

- **What another device has changed is read whole**, on the thread that writes, so it is read after
  everything that was changed here. If something changes here meanwhile, it is read once more.
- **Syncing puts the computer on the network**, as opening the file transfer does, so it is there the next
  time the app is opened. Turning it on is when Windows' firewall asks.
- **Another device's wish to be paired opens a dialog over any page**, as files that are offered do, and
  flashes the taskbar's button.

## Requests

- **YouTube is asked in English (`hl=en`)** and the app words counts and dates itself. YouTube only
  gives them as text, and reading that text in every language isn't possible. YouTube Music is asked in
  the app's language, since its shelves' titles are shown as they come. What it says about songs and
  lists is shown in its own words too.
- **What is live is asked for as a visitor** that YouTube gave a name to. Without one it answers the
  first part and nothing for the next.
- **Covers are asked for in the size they are drawn in.** Google's picture servers scale them by a part
  of the address. Only a few sizes are used, so that a cover is seldom fetched twice.
- **What subscriptions uploaded comes from the channels' RSS feeds.** They are a tenth of the size of a
  channel's page and need no key. YouTube makes them anew every 15 minutes, so a channel isn't asked
  sooner. Eight are asked at once, and what came is kept even if the rest is broken off. Pictures aren't
  in the feeds: they come from the channels' pages, once in 30 days.
- **The lists of a channel's uploads stand in for a feed that YouTube refuses.** It answers 503 to nearly
  all feeds once hundreds are asked for: of 315 channels 8 came, and asking again brought 10 more. The
  lists came for all 315, in 42 seconds. They take ten times as much, so the feeds are still asked
  first, and rest for 15 minutes after one was refused. One list has everything with its dates, and a
  second one says which of that are Shorts. It is only asked for if something is short enough to be one.
- **The home page of YouTube Music is kept for the next time the app is opened**, where it shows at once.
  It is asked for again if it is older than an hour, as on the phone.
- **What can be asked for again is in the folder for caches**, the pictures, that page, and what
  subscriptions uploaded, and what the user made is in the one for the app's data.
