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

Creating a player calls `load()` by itself.

**Which versions.** The client API must be 1.109 or newer, of major version 1 or
2 (mpv 0.33 is the first with 1.109; 0.34 to 0.42 are tested, and an mpv without
an option an untrusted player needs refuses to make one). The version is
checked, and every function rinch
calls is looked up, before a library is accepted. One that is too old is
`LibmpvError::UnsupportedVersion`, which says its version; one that is
incomplete is `LibmpvError::MissingSymbol`.

**Where the system's copy is looked for.** Never in the current directory.

| | Looked for |
|---|---|
| Linux, other Unixes | `libmpv.so.2`, then `libmpv.so.1`, as the dynamic loader finds them |
| macOS | `libmpv.2.dylib`, then `libmpv.1.dylib`, in the app bundle's `Frameworks`, `/opt/homebrew/lib`, `/usr/local/lib`, `/opt/local/lib` |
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
  Windows network path.
- That file is the only one it opens. Nothing in it (a playlist, EDL, cue
  sheet, HLS or DASH manifest, concat script, Matroska ordered chapters) can
  name another, and none beside it (subtitles, audio, covers, settings) is
  opened.
- It reads no configuration and runs no scripts.
- It plays the containers a browser plays, and other common ones: MP4/MOV,
  Matroska/WebM, Ogg, AVI, FLV, MPEG-TS, MPEG-PS, ASF/WMV, MP3, AAC, FLAC, WAV,
  AIFF and AMR.
- It shows no subtitles and uses no fonts from the file.
- It uses no hardware decoder.
- It reads at most 32 MB ahead, and writes nothing: no resume position, history
  or cache.
- A frame is at most 8192 pixels on a side and 8192 × 4320 in area. Change it
  with `UntrustedOptions::max_side` and `max_pixels`. A file over the limit is
  refused, before a frame of it is allocated, whether it says so at the start,
  turns out to, changes size later, or gets there by its pixel aspect ratio.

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
