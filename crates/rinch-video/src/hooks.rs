//! Video player creation.
//!
//! Provides [`use_video_player`] for creating and managing a video player
//! instance within a component.

use rinch_core::Signal;

use crate::player::Polling;
use crate::{PlaybackState, PlayerOptions, VideoError, VideoPlayer, VideoPlayerBackend};

/// Create a video player for the given source.
///
/// The player is created directly since component functions run once.
/// No hook registry needed — just create the player and return it.
///
/// # Example
///
/// ```ignore
/// use rinch::prelude::*;
/// use rinch_video::use_video_player;
///
/// #[component]
/// fn app() -> NodeHandle {
///     let player = use_video_player("my_video.mp4");
///     rsx! {
///         div {
///             p { {|| format!("Position: {:.1}s", player.position.get())} }
///             button { onclick: { let p = player.clone(); move || p.toggle() }, "Play/Pause" }
///         }
///     }
/// }
/// ```
///
/// # When libmpv is loaded
///
/// Here, by every function that creates a player, on the desktop: libmpv is
/// loaded unless it is already, and an mpv core with its threads is started,
/// also when `src` is empty and when the player starts paused. (An untrusted
/// source that cannot be opened is an error before that.)
/// [`VideoViewport`](crate::VideoViewport) and
/// [`VideoControls`](crate::VideoControls) load nothing, and
/// [`available`](crate::available), [`load`](crate::load) and
/// [`load_from`](crate::load_from) load the library without keeping a core.
///
/// So that a page with a video on it loads nothing until it is played, create
/// the player in a component that is rendered only then:
///
/// ```ignore
/// #[component]
/// fn Clip(path: String) -> NodeHandle {
///     let player = use_video_player(&path);
///     rsx! { VideoViewport { player: player, style: "flex: 1;" } }
/// }
///
/// #[component]
/// fn app() -> NodeHandle {
///     let playing = Signal::new(false);
///     rsx! {
///         div {
///             if playing.get() {
///                 Clip { path: "my_video.mp4" }
///             } else {
///                 button { onclick: move || playing.set(true), "Play" }
///             }
///         }
///     }
/// }
/// ```
pub fn use_video_player(src: &str) -> VideoPlayer {
    use_video_player_with(src, &PlayerOptions::new())
}

/// Create a video player that starts paused (no autoplay).
///
/// The user must call `player.play()` to begin playback.
/// Useful when multiple players exist and only one should play at a time.
///
/// It loads libmpv and starts a core all the same (see [`use_video_player`]).
pub fn use_video_player_paused(src: &str) -> VideoPlayer {
    use_video_player_with(src, &PlayerOptions::new().paused(true))
}

/// Create a video player with `options`.
///
/// If it cannot be created, the player returned plays nothing and is in the
/// state [`PlaybackState::Error`], for good: another source does not help it.
/// [`try_use_video_player_with`] answers the error instead. Either loads libmpv, as [`use_video_player`] says.
pub fn use_video_player_with(src: &str, options: &PlayerOptions) -> VideoPlayer {
    let player = create_platform_player(src, options).unwrap_or_else(|e| {
        tracing::error!("Failed to create video player: {e}");
        not_created(e.to_string())
    });
    clean_up_with_the_component(player)
}

/// The player shown for one that could not be created, and why it could not.
fn not_created(reason: String) -> VideoPlayer {
    let state = Signal::new(PlaybackState::Error(reason.clone()));
    let playing = Signal::new(false);
    let mut player = VideoPlayer::new(Box::new(NotCreated {
        reason,
        state,
        playing,
    }));
    player.state = state;
    player.playing = playing;
    player
}

/// The backend of a player that could not be created. It plays nothing, and
/// shows the error again when `play()`, `pause()` or a new source has written
/// another state.
struct NotCreated {
    reason: String,
    state: Signal<PlaybackState>,
    playing: Signal<bool>,
}

impl VideoPlayerBackend for NotCreated {
    fn play(&self) {}
    fn pause(&self) {}
    fn seek(&self, _seconds: f64) {}
    fn set_volume(&self, _vol: f32) {}
    fn set_muted(&self, _muted: bool) {}
    fn set_source(&self, _src: &str) {}
    fn cleanup(&self) {}

    fn poll_updates(&self) {
        self.playing.set_if_changed(false);
        self.state
            .set_if_changed(PlaybackState::Error(self.reason.clone()));
    }

    fn polling(&self) -> Polling {
        match self.state.try_get() {
            Some(PlaybackState::Error(_)) | None => Polling::Done,
            Some(_) => Polling::Needed,
        }
    }
}

/// Create a video player with `options`, or answer why it cannot be created.
/// libmpv is loaded as [`use_video_player`] says.
///
/// ```ignore
/// use rinch_video::{PlayerOptions, UntrustedOptions, try_use_video_player_with};
///
/// let options = PlayerOptions::new().untrusted(UntrustedOptions::new());
/// match try_use_video_player_with("/home/me/Downloads/clip.mp4", &options) {
///     Ok(player) => rsx! { VideoViewport { player: player, style: "flex: 1;" } },
///     Err(e) => rsx! { p { {e.to_string()} } },
/// }
/// ```
pub fn try_use_video_player_with(
    src: &str,
    options: &PlayerOptions,
) -> Result<VideoPlayer, VideoError> {
    create_platform_player(src, options).map(clean_up_with_the_component)
}

fn clean_up_with_the_component(player: VideoPlayer) -> VideoPlayer {
    // Unregister the player when the component that created it is unmounted
    // (issue #141).
    //
    // The player's eight `Signal`s are minted right here, so they belong to the
    // component's scope and are freed when it is disposed — while `play()` has
    // handed a clone to the process-lifetime `ACTIVE_PLAYERS` list that the
    // event loop polls every frame. Without this the very next frame reads a
    // freed signal and panics, and because nothing else ever removes the entry
    // it panics again on every frame after that.
    //
    // `cleanup` reads no signals itself, and cleanups run before the scope's
    // signals are freed, so this is safe in both directions.
    let doomed = player.clone();
    rinch_core::reactive::on_cleanup(move || doomed.cleanup());

    player
}

/// Create a platform-appropriate video player.
#[cfg(not(target_arch = "wasm32"))]
fn create_platform_player(src: &str, options: &PlayerOptions) -> Result<VideoPlayer, VideoError> {
    crate::native::mpv_player::create(src, options)
}

#[cfg(target_arch = "wasm32")]
fn create_platform_player(src: &str, options: &PlayerOptions) -> Result<VideoPlayer, VideoError> {
    if options.untrusted.is_some() {
        return Err(VideoError::UntrustedUnsupported);
    }
    Ok(crate::web::create_web_player(src))
}
