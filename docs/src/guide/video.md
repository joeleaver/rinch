# Video

The `video` feature adds `rinch::video` (the `rinch-video` crate): a player, a
viewport that shows it, and controls.

```toml
rinch = { version = "0.1", features = ["desktop", "components", "theme", "video"] }
```

```rust,ignore
use rinch::prelude::*;
use rinch::video::{VideoControls, VideoViewport, use_video_player};

#[component]
fn app() -> NodeHandle {
    let player = use_video_player("/home/me/clip.mp4");
    rsx! {
        div { style: "display: flex; flex-direction: column; height: 100%;",
            VideoViewport { player: player.clone(), style: "flex: 1;" }
            VideoControls { player: player }
        }
    }
}
```

On the web the browser plays the video. On the desktop libmpv does.

## Seeking

`player.seek(seconds)` sets `player.position` to `seconds` at once, and the
picture there is shown whether the player is playing, paused, or stopped at the
end (where it stays paused, now at the new place). `player.seeking` is `true`
from the call until the player has that picture, or the seek failed. Until then
`position` stays where the seek put it: a report from before the seek does not
move it back.

- **A seek that fails** (one made while the file is still loading, say) ends
  `seeking`, and `position` is set to where mpv is if it can say. If it cannot
  yet, `position` keeps the value the seek gave it until the player next
  reports where it is.
- **A seek past the end while paused** shows the last picture, and the player
  stays `Paused` there, as mpv does. It is `Ended` once it is played on.

```rust,ignore
let player = use_video_player("/home/me/clip.mp4");
let seeking = player.seeking;
rsx! {
    span { {move || if seeking.get() { "Seeking…" } else { "" }} }
}
```

`seeking` is set by the built-in players only; with a backend of your own
(`VideoPlayer::new`) it stays `false`.

## libmpv is loaded at run time

Nothing links libmpv. An app with the `video` feature builds without any libmpv
package, and starts on a machine that has no libmpv. There, a player is in the
state `PlaybackState::Error`, and `try_use_video_player_with` answers
`VideoError::Libmpv`.

```rust,ignore
use rinch::video;

if !video::available() {
    // Offer to install it, or fetch a copy and:
    video::load_from(Path::new("/opt/my-app/lib/libmpv.so.2"))?;
}
```

| Function | What it does |
|---|---|
| `available() -> bool` | Loads the system's libmpv if none is loaded yet. `true` if one is loaded. Always `true` on the web. |
| `load() -> Result<LibmpvVersion, LibmpvError>` | The same, with the client API version or the reason. |
| `load_from(&Path) -> Result<(), LibmpvError>` | Loads the app's own copy, from an absolute path. |

**When it is loaded.** Creating a player calls `load()` by itself and starts an
mpv core: every `use_video_player` variant does, also with an empty source and
also paused. (An untrusted source that cannot be opened fails before that.)
`available()`, `load()` and `load_from` load the library and keep no core
running. `VideoViewport` and `VideoControls` load nothing. On the web nothing is
loaded. To load nothing until a person presses Play, render the component that
creates the player only then:

```rust,ignore
#[component]
fn Clip(path: String) -> NodeHandle {
    let player = use_video_player(&path);
    rsx! { VideoViewport { player: player, style: "flex: 1;" } }
}

#[component]
fn app() -> NodeHandle {
    let playing = Signal::new(false);
    rsx! {
        div {
            if playing.get() {
                Clip { path: "/home/me/clip.mp4" }
            } else {
                button { onclick: move || playing.set(true), "Play" }
            }
        }
    }
}
```

**Which versions.** The client API must be 1.109 or newer, of major version 1 or
2, and mpv 0.34 or newer (0.34 to 0.42 are tested). mpv 0.33 has the client API
of 0.34, so a library of major version 1 is asked for its `mpv-version`; one
that says 0.33, or no release at all, is `LibmpvError::UnsupportedRelease`,
which says what it answered. One that cannot make the core it is asked
through (out of memory, say), or whose core does not answer, is
`LibmpvError::CannotStart`, which says which step failed and mpv's reason. The version is checked, and every function rinch
calls is looked up, before a library is accepted. One that is too old is
`LibmpvError::UnsupportedVersion`, which says its version; one that is
incomplete is `LibmpvError::MissingSymbol`. If none can be opened,
`LibmpvError::NotFound` has the dynamic loader's reason for each. An mpv without
an option an untrusted player needs refuses to make one; a build without
scripting is not such a one.

**`LC_NUMERIC` must be "C".** mpv creates no core otherwise. A Rust program
starts with it and keeps it until something calls `setlocale(LC_ALL, "")`, as
GTK and Qt do. Then a player is `LibmpvError::NumericLocale`, which says what it
is (on Windows, a `VideoError::Mpv` that names this as a possible reason). Set it
back with `setlocale(LC_NUMERIC, "C")` at the program's start, before it has
other threads. rinch does not: `setlocale` is not safe beside other threads.

**Where the system's copy is looked for.**

| | Looked for |
|---|---|
| Linux, other Unixes | `libmpv.so.2`, then `libmpv.so.1`, as the dynamic loader finds them; in the current directory only if `LD_LIBRARY_PATH` or the program's rpath has an empty or relative element |
| macOS | `libmpv.2.dylib`, then `libmpv.1.dylib`, in the app bundle's `Frameworks` (of a program in `*.app/Contents/MacOS`), `/opt/homebrew/lib`, `/usr/local/lib`, `/opt/local/lib` |
| Windows | `libmpv-2.dll`, then `mpv-2.dll`, in the program's own folder, then `System32`; never on `PATH` |
| Android | the app's own `libmpv.so` |

On Windows the DLLs that libmpv itself needs are looked for in the same places:
beside the program for the system's copy, beside the library for `load_from`,
and in `System32`. Not on `PATH` either way.
The usual builds (shinchiro's) need only `System32` DLLs, one of which,
`vulkan-1.dll`, comes with a graphics driver: ship it too for a machine without.

**A failure is not remembered.** After `available()` said `false`, or a load
failed, a later one in the same process can succeed. If a file was opened and
then refused (too old, say), put the better copy at another path: the operating
system may keep the first one mapped under its path.

**A success is for good.** A loaded library is never swapped or unloaded,
whether or not a player is using it. From then on `load_from` is `Ok` for that
same file and `LibmpvError::AlreadyLoaded` for any other. Call it before
anything that loads the system's copy, `available()` included.

**Any thread may load.** When several do at once, one loads and the others get
its answer.

## Files from strangers

A media player is a lot of code to point at a file you did not make. mpv's
defaults are a person's own player's: it opens the subtitles beside a file, and
a "video" can be a playlist naming any other file or URL. An **untrusted**
player does none of that:

```rust,ignore
use rinch::video::{PlayerOptions, UntrustedOptions, try_use_video_player_with};

let options = PlayerOptions::new().untrusted(UntrustedOptions::new());
match try_use_video_player_with("/home/me/Downloads/clip.mp4", &options) {
    Ok(player) => rsx! { VideoViewport { player: player, style: "flex: 1;" } },
    Err(e) => rsx! { p { {e.to_string()} } },
}
```

- It plays a regular local file and nothing else: no URL, pipe, device or
  Windows network path. On Windows a drive letter mapped to a network share, and
  a link or junction to one, are taken for local: opening them reaches the
  network.
- That file is the only one it opens. Nothing in it (a playlist, EDL, cue
  sheet, HLS or DASH manifest, concat script, Matroska ordered chapters) can
  name another, and none beside it (subtitles, audio, covers, settings) is
  opened.
- It reads no configuration and runs no scripts.
- It plays the containers a browser plays, and other common ones: MP4/MOV,
  Matroska/WebM, Ogg, AVI, FLV, MPEG-TS, MPEG-PS, ASF/WMV, MP3, AAC, FLAC, WAV,
  AIFF and AMR.
- It shows no subtitles and uses no fonts from the file.
- It uses FFmpeg's software decoders and nothing else: no hardware, no driver
  and no decoder of the operating system. They are listed by name, so an
  unusual codec in one of those containers may not play. Surround sound is
  decoded, not passed through. The pictures it decodes are H.264, HEVC, VVC,
  VP8, VP9, AV1 (with dav1d or libaom), Theora, MPEG-1, MPEG-2, MPEG-4 Part 2
  and its Microsoft versions, H.261, H.263, CAVS, Dirac, On2's VP3 to VP7,
  the Flash and Windows Media codecs (VC-1 among them), RealVideo, Motion JPEG, JPEG 2000, ProRes, DNxHD,
  DV, CineForm, HAP, older AVI and QuickTime codecs (Cinepak, Indeo, Sorenson,
  QuickTime RLE and others), PNG, FFV1, HuffYUV, Ut Video, Lagarith and
  uncompressed video. **Image formats are not among them**: a video track of
  GIF, WebP, APNG, BMP, TIFF or QOI frames is refused ("no picture of the
  video could be decoded"). Their decoders are left out on purpose: each is
  more code that a stranger's file reaches. The exact list is
  `crates/rinch-video/src/native/software_decoders.rs`.
- It reads at most 32 MB ahead, and writes nothing: no resume position, history
  or cache.
- A picture is at most 8192 pixels on a side and 8192 × 4320 in area. Change it
  with `UntrustedOptions::max_side` and `max_pixels`. A file over the limit is
  refused, before a frame of it is allocated, whether it says so at the start,
  turns out to, changes size later, or gets there by its pixel aspect ratio. A
  player that starts paused says so too, without being played.

**A file can still exhaust the process's memory.** The limits are of one decoded
picture. A decoder keeps as many as the file has it keep, and the index of a
file is as large as the file says: a few hundred bytes can make the process use
gigabytes, and the system end it. Open an untrusted file only when the user asks
for that file, never by itself for a preview. Decoding in a separate,
memory-capped process is issue #3121.

If any of that cannot be set up, there is no player but an error. Nothing a
player can be asked to do afterwards changes it: `set_source` takes another
local file under the same rules, and anything else puts the player in
`PlaybackState::Error` until the next source.

The decoders still run in the app's own process, so this limits what a file can
*reach*, not what a bug in a decoder could do. For that, run the player in a
process with a sandbox around it.

There are no untrusted players on the web, where the page's content security
policy is the control: asking for one is `VideoError::UntrustedUnsupported`.

A player without `untrusted` keeps mpv's defaults, and plays whatever mpv can
open.
