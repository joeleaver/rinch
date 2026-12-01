//! How a player is created.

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
    /// another file or a URL. There is no hardware decoding, no embedded
    /// subtitles, and the size of a frame is limited. Whatever cannot be set
    /// up as required is an error: there is no partly locked-down player.
    ///
    /// The choice is made here and cannot be changed on the player: every
    /// source given to it later, through
    /// [`set_source`](crate::VideoPlayer::set_source), is held to the same
    /// rules.
    ///
    /// This limits what a file can reach, not what a bug in a decoder could
    /// do: decoding still happens in the app's own process.
    ///
    /// Desktop only. On the web, creating one is an error
    /// ([`VideoError::UntrustedUnsupported`](crate::VideoError::UntrustedUnsupported)).
    pub fn untrusted(mut self, options: UntrustedOptions) -> Self {
        self.untrusted = Some(options);
        self
    }
}

/// The limits of an untrusted player.
///
/// Files that exceed one are refused: the player's state becomes
/// [`PlaybackState::Error`](crate::PlaybackState::Error).
#[derive(Debug, Clone)]
pub struct UntrustedOptions {
    pub(crate) max_side: u32,
    pub(crate) max_pixels: u32,
}

impl Default for UntrustedOptions {
    /// Frames up to 8192 x 4320 pixels in area (8K), and 8192 on a side (what
    /// every GPU can hold in a texture).
    fn default() -> Self {
        Self {
            max_side: 8192,
            max_pixels: 8192 * 4320,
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
    /// frame takes four bytes of memory for each, and the decoder's own
    /// copies.
    pub fn max_pixels(mut self, pixels: u32) -> Self {
        self.max_pixels = pixels;
        self
    }
}
