# Downloader

A tool that downloads what a link leads to, and the browser extension that finds such links and hands them
over. This file says how both work, what was decided on the way, and what was tried.

It is for large files, whose downloads a browser gives up when the connection breaks off, and for videos that a
page plays without offering a file.

## Structure

```
core/src/downloader.rs          What is being downloaded, which an app waits for and draws
core/src/downloader/entry.rs    What is kept of a download when the app is closed
core/src/downloader/file.rs     A file over several connections
core/src/downloader/lists.rs    HLS lists of any site
core/src/downloader/stream.rs   A video that comes in parts
core/src/downloader/join.rs     One MP4 file made of them
core/src/downloader/web.rs      Asking as the browser did
core/src/downloader/names.rs    What a file is called

desktop/src/downloader.rs           What the app does with it, and the dialogs' answers
desktop/src/screens/downloader.rs   The page
desktop/src/host.rs                 Takes what the extension hands over
desktop/src/browser.rs              Tells the browsers where the app is

mobile/bridge/src/downloader.rs              The core for Kotlin
mobile/app/src/main/java/dev/odest/some/
  download/LinkDownloads.kt                 What the app does with it
  download/LinkDownloadService.kt           Keeps the app going meanwhile
  ui/tools/DownloaderScreen.kt              The page
  ui/tools/DownloadChoiceSheet.kt           Asks what is wanted of a video

browser-extension/src/              Finds videos and takes downloads over
browser-extension/popup/            What its button opens
browser-extension/tests/            Run them with `npm test` there
```

## Boundaries

- **Nothing that is protected is downloaded.** If a video's list names a DRM system, the extension and the app say
  that it is protected and stop there. The app never looks for a key of such a system. AES-128, whose key the
  list gives to everybody who may read it, is part of HLS and is read.
- **Nothing is made for a single site**, and nothing gets around a login or a check for bots. The app only asks for
  what the browser was given, with the same cookies.
- **HTTP and HLS only.** There are no torrents and no FTP. DASH isn't supported, and the app says so.
- **Links to YouTube go the way they always go in Some**, with the quality from Settings, and show on the page while
  they are being saved.
- **The extension leaves YouTube alone**, its player on other pages included: it finds nothing there, and its entry in
  the browser's menu isn't there for links to it. Chrome's store takes no extension that helps to download from it.

## Decisions

### Files

- **Up to five connections fetch one file**, and three downloads run at once. What is left of a slow connection's
  piece is shared with one that has nothing to do. A server that refuses more connections gets fewer.
- **What has come is written down every few seconds**, so a lost connection, a closed app, or a crash costs only
  the last ones. Whatever was running goes on when the app is opened again.
- **A file that changed on the server is begun anew**, which its `ETag` or its date tells, instead of being put
  together from two.
- **A link that leads to a page says so** and saves nothing. Those have mostly run out, or need a login.
- **Files get Windows' mark of the web**, as from a browser, so that it warns about programs.
- **Songs and videos go to Music and Videos, everything else to Downloads**, as with file transfer.

### Videos

- **The parts are put into one MP4 file without converting them.** If they can't be, such as when the sound changes
  its kind on the way, the parts are saved one after the other as `.ts`, which players know, too.
- **What to download is asked once the list was read**: the name, video or sound, and the quality with its size. The
  one from Settings is chosen already. Closing the dialog forgets the download. On the desktop it can open over any
  page, since the browser may have sent the video, so a message then leads to the downloads.
- **How far one is is said in percent, not with a whole size.** No list says how large a video is. What it is guessed
  from changes with every part, while the share of its length that is there only grows.
- **The parser of the lists is our own.** What there is as a library is hardly maintained, and only a small part of the
  format is needed.

### The extension

- **It listens to what a page loads** rather than looking through the page. Addresses are known by their endings and
  kinds, and lists that go by another name by their first line.
- **What belongs together is one entry**, named after the page, with its length, as addresses say nothing to anyone.
- **Downloads of 50 MB and more go to Some**, which the popup can turn off. The browser's own is only canceled once
  Some has it. "Use the browser" gives it back.
- **What a form has sent stays with the browser**, as it can't be asked for a second time.
- **A link can be copied**, too, that of a live video as well. Of a video in parts it is the list with all of its
  qualities. Some links only open with the cookies of the browser, which a copied one goes without.
- **Headers and cookies go along**, or many servers refuse. They stay on the computer, with the download, and are
  gone with it.

### Between the two

- **Native messaging connects them**, so no port is open that other pages could reach. The browser starts `some.exe`
  for each message, which passes it on to the Some that is open or opens it. Only our extension's ID is heard.
- **Opening the page tells the browsers where the app is**, in the registry under Chrome, Edge, and Chromium. Brave
  reads Chrome's. The last Some that opened it is the one that gets the messages.
- **The extension isn't in a store.** It is installed beside the app and loaded from there with the browser's developer
  mode. The page's button says how.
- **It has a version of its own** in its manifest, which release-please raises. As it is installed with the app, a
  feature or fix of it releases the app, too.

### On Android

- **Links are typed or pasted.** The extension is for the desktop only.
- **A file is downloaded in the app's own folder and then copied** to Music, Movies, or Download, as MediaStore takes
  nothing that was written elsewhere. For that moment it needs its room twice.
- **A foreground service keeps the app going** while something is on its way. Since Android 15 it may stay for six
  hours a day while the app is away. Then the downloads are paused, and nothing of them is lost.
- **Without a connection the phone may sleep.** It is only kept awake while something is coming.
- **Links to YouTube show in their own notifications**, as from anywhere else in the app, and not on the page.

## Done

- The core, in tests against a server that breaks off, refuses, lies about sizes, and changes files, and with public
  test streams.
- The desktop app, in its real window with a server on the same computer: files of 300 MB that came out the same
  although the connection broke off, and after the app was closed or killed in the middle; pausing, canceling, and
  going on; a video in parts that went on after the app was closed; several links at once; a link to YouTube.
- The extension with the app, in Edge without a window: a download that needs a cookie, with the app open and closed,
  a video of a page, and giving a download back.
- The Android app, on an emulator with Android 15: files of 300 MB that came out the same, with the screen off, after
  the app was killed, and after the network was lost; pausing on the page and in the notification; a video in parts and
  its sound alone; a link to YouTube; narrow, wide, and sideways screens; the release build.

## Next

- To be tried in a browser with a window, Brave above all, on real sites, and on a phone.
