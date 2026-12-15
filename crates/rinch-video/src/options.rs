//! How a player is created.

use crate::isolation::Isolation;

/// Options for [`use_video_player_with`](crate::use_video_player_with).
///
/// The default is what [`use_video_player`](crate::use_video_player) creates:
/// a player that starts playing, for sources the app trusts.
#[derive(Debug, Clone, Default)]
pub struct PlayerOptions {
    pub(crate) paused: bool,
    pub(crate) untrusted: Option<UntrustedOptions>,
}

impl PlayerOptions {
    /// The defaults.
    pub fn new() -> Self {
        Self::default()
    }

    /// Start paused rather than playing. Ignored on the web.
    pub fn paused(mut self, paused: bool) -> Self {
        self.paused = paused;
        self
    }

    /// Create a locked-down player, for files from strangers.
    ///
    /// It plays one kind of source: the path of a regular local file. That
    /// file is the only thing it opens. It reads no configuration, scripts or
    /// neighbouring files, and nothing inside the file can make it open
    /// another file or a URL. Only FFmpeg's software decoders are used, there are
    /// no embedded subtitles, and the size of a picture is limited. Whatever cannot be set
    /// up as required is an error: there is no partly locked-down player.
    ///
    /// The choice is made here and cannot be changed on the player: every
    /// source given to it later, through
    /// [`set_source`](crate::VideoPlayer::set_source), is held to the same
    /// rules.
    ///
    /// This limits what a file can reach, not what a bug in a decoder could
    /// do: decoding happens in the app's own process. **Nor is the file's use
    /// of memory limited**: the limits are of one decoded picture, and a
    /// hostile file of a few hundred bytes can make the process use gigabytes
    /// and so end it. Open one only when the user asks for that file, never by
    /// itself to show a preview; or decode it in a process of its own, whose
    /// memory is capped, with [`UntrustedOptions::isolated`].
    ///
    /// A paused player also says when its file is refused, without being
    /// played. On Windows, a drive letter mapped to a network share, and a
    /// link or junction to one, count as local: opening such a path reaches
    /// the network.
    ///
    /// Desktop only. On the web, creating one is an error
    /// ([`VideoError::UntrustedUnsupported`](crate::VideoError::UntrustedUnsupported)).
    pub fn untrusted(mut self, options: UntrustedOptions) -> Self {
        self.untrusted = Some(options);
        self
    }
}

/// The limits of an untrusted player, each of them on one picture. They do not
/// add up to a limit on memory (see [`PlayerOptions::untrusted`]); a player
/// made [`isolated`](Self::isolated) has one.
///
/// Files that exceed one are refused: the player's state becomes
/// [`PlaybackState::Error`](crate::PlaybackState::Error).
#[derive(Debug, Clone)]
pub struct UntrustedOptions {
    pub(crate) max_side: u32,
    pub(crate) max_pixels: u32,
    pub(crate) isolation: Option<Isolation>,
}

impl Default for UntrustedOptions {
    /// Frames up to 8192 x 4320 pixels in area (8K), and 8192 on a side (what
    /// every GPU can hold in a texture).
    fn default() -> Self {
        Self {
            max_side: 8192,
            max_pixels: 8192 * 4320,
            isolation: None,
        }
    }
}

impl UntrustedOptions {
    /// The default limits.
    pub fn new() -> Self {
        Self::default()
    }

    /// The most pixels a frame may be wide or high.
    pub fn max_side(mut self, pixels: u32) -> Self {
        self.max_side = pixels;
        self
    }

    /// The most pixels a frame may have, both as coded and as displayed. A
    /// frame takes four bytes of memory for each. The decoder's own copies
    /// come on top, as many at once as the file has it keep.
    pub fn max_pixels(mut self, pixels: u32) -> Self {
        self.max_pixels = pixels;
        self
    }

    /// Open and decode each file in a process of its own, whose memory is
    /// capped ([`Isolation::memory_limit`]).
    ///
    /// A file that needs more memory than that, a decoder that crashes, and
    /// one that stops answering ([`Isolation::timeout`]) end that process
    /// only: the player's state becomes
    /// [`PlaybackState::Error`](crate::PlaybackState::Error), and the next
    /// source is decoded in a new process. Everything else about an untrusted
    /// player holds there too. mpv plays the sound from that process.
    ///
    /// **The program must call
    /// [`run_isolated_decoder_if_asked`](crate::run_isolated_decoder_if_asked)
    /// first in `main`**: the decoder process is the program itself, started
    /// again. Without the call, creating such a player is an error
    /// ([`VideoError::DecoderProcess`](crate::VideoError::DecoderProcess)).
    ///
    /// Linux only for now. Elsewhere creating one is
    /// [`VideoError::IsolationUnsupported`](crate::VideoError::IsolationUnsupported),
    /// as is any untrusted player on the web.
    pub fn isolated(mut self, isolation: Isolation) -> Self {
        self.isolation = Some(isolation);
        self
    }
}
