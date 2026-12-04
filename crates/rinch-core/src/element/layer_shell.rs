//! Outputs (monitors) and Wayland `wlr-layer-shell` surfaces: [`OutputId`],
//! [`LayerSurface`] and the types its fields take.

/// An output's (monitor's) identity (issue #2658): `rinch::outputs::Output::id`.
///
/// Every output has one, whether or not the platform names it, and no two
/// outputs connected at the same time share one, so it is the key for a
/// window per output. It stays the same for as long as the output stays
/// connected (through a change of mode, scale, position or rotation); an
/// output connected again may come back with another. It means nothing
/// across runs: an app that remembers an output between sessions keeps its
/// name.
///
/// It is the platform's own number for the output: the `wl_output` global's
/// name on Wayland, the RandR CRTC on X11, the `HMONITOR` on Windows, the
/// `CGDirectDisplayID` on macOS. Compare ids; do not read meaning into the
/// number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OutputId(u64);

impl OutputId {
    /// The id whose number is `raw`. **For tests**: an app reads real ids
    /// from `outputs()` and never makes one, since the number is the
    /// platform's and means nothing on its own. A test of a component that
    /// takes an output list builds its `Output`s with ids made here, one
    /// number per output:
    ///
    /// ```
    /// use rinch_core::element::OutputId;
    /// let (left, right) = (OutputId::from_raw(1), OutputId::from_raw(2));
    /// assert_ne!(left, right);
    /// assert_eq!(left, OutputId::from_raw(1));
    /// ```
    ///
    /// An id made up this way names no real output: a window placed by it
    /// is not made (see [`LayerSurface::output_id`]).
    pub const fn from_raw(raw: u64) -> Self {
        OutputId(raw)
    }

    /// The platform's number (the shell reads it to place a window).
    #[doc(hidden)]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// The platform's number, so an id can be a `key:` in rsx (which takes any
/// `ToString`) or appear in a log line.
impl std::fmt::Display for OutputId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A Wayland `wlr-layer-shell` surface's configuration (issue #2413):
/// [`WindowProps::wayland_layer`](super::WindowProps::wayland_layer), and `set_current_window_layer` at run time.
///
/// The fields are the protocol's (`zwlr_layer_surface_v1`), in logical
/// pixels. A layer surface is placed by the compositor from its anchors and
/// margins, never by a position:
///
/// - Anchored to one edge, it sits against that edge, centred along it.
/// - Anchored to two adjacent edges, it sits in that corner.
/// - Anchored to both edges of an axis, it is centred on that axis, or — with
///   [`compositor_size`](Self::compositor_size) on that axis — stretched to
///   the output's extent less the margins.
/// - Anchored to none, it is centred on the output.
///
/// A full-width bar at the bottom of its output that keeps maximised windows
/// above it:
///
/// ```
/// use rinch_core::element::{LayerAnchor, LayerAxes, LayerExclusiveZone, LayerSurface};
/// let bar = LayerSurface {
///     anchor: LayerAnchor::BOTTOM | LayerAnchor::LEFT | LayerAnchor::RIGHT,
///     exclusive_zone: LayerExclusiveZone::Reserve(32),
///     compositor_size: LayerAxes::WIDTH,
///     ..Default::default()
/// };
/// // With `WindowProps { height: 32, wayland_layer: Some(bar), .. }`.
/// # let _ = bar;
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LayerSurface {
    /// The layer it is stacked in.
    pub layer: LayerShellLayer,
    /// The output edges it is anchored to.
    pub anchor: LayerAnchor,
    /// Distances from the anchored edges (a margin on an edge it is not
    /// anchored to has no effect).
    pub margins: LayerMargins,
    /// What it does with the edge it is anchored to, and with other
    /// surfaces' reserved space.
    pub exclusive_zone: LayerExclusiveZone,
    /// Whether it takes keyboard focus.
    pub keyboard: LayerKeyboard,
    /// The output, by connector name (`DP-1`, `eDP-1`, as `wlr-randr` or
    /// `kscreen-doctor -o` list them); `None` lets the compositor choose. An
    /// unknown name is the compositor's choice too. The protocol fixes a
    /// surface's output when it is made, so a change at run time makes the
    /// surface again on the new output.
    pub output: Option<String>,
    /// The output by its [`OutputId`] (`rinch::outputs::Output::id`), which
    /// every output has, named or not; it wins over [`output`](Self::output).
    /// It is how a surface goes on an output the platform gives no name (a
    /// Wayland `wl_output` older than version 4; issue #2658). A change at
    /// run time makes the surface again, as a new `output` does.
    ///
    /// **An id no output has is never the compositor's choice.** An id comes
    /// from `outputs()`, so an unknown one is an output that went away between
    /// the list and the surface (for a window per output, the compositor's
    /// choice would be a second wallpaper or panel on an output that has its
    /// own). Such a window is not made: its handle reports closed
    /// (`is_open()` false, gone from `windows()`), the `Window` element's
    /// `on_closed` is called once, `on_close_requested` is never asked, and a
    /// warning is logged. A window given one at run time
    /// (`set_current_window_layer`) closes the same way. An unknown *name*
    /// stays the compositor's choice.
    pub output_id: Option<OutputId>,
    /// The axes whose size the compositor assigns (the protocol's size 0):
    /// the width needs [`LayerAnchor::LEFT`] and [`LayerAnchor::RIGHT`], the
    /// height [`LayerAnchor::TOP`] and [`LayerAnchor::BOTTOM`]. The window's
    /// content lays out to the size the compositor gives, and again when it
    /// changes (a new output mode, other surfaces' exclusive zones).
    /// `WindowProps::width`/`height` is then only the first frame's size on
    /// that axis. Asked on an axis not anchored to both edges, where the
    /// protocol forbids 0, it is not sent and the window's own size is used
    /// (a warning is logged).
    pub compositor_size: LayerAxes,
    /// The surface's namespace, the protocol's name for what the surface is
    /// (`get_layer_surface`'s `namespace`). A compositor may treat a surface
    /// by it: KWin, for one, gives the window a type by it (`dock`,
    /// `desktop`, `notification`, `on-screen-display`, ...), which decides
    /// its animations, whether show-desktop hides it and whether its
    /// overview lays it out as a window. `None` uses the window's app id:
    /// [`WindowProps::app_id`](super::WindowProps::app_id), or without one the id rinch gives the window
    /// from the executable's name.
    ///
    /// The protocol fixes it when the surface is made: a different one given
    /// to a live surface (`set_current_window_layer`) is ignored, and a
    /// warning is logged the first time for the name the surface was made
    /// under. A window not yet made, or hidden, is made with the one given
    /// (and a refusal on that surface is warned of again).
    pub namespace: Option<String>,
}

/// The layer a [`LayerSurface`] is stacked in, bottom to top. Ordinary
/// windows are between `Bottom` and `Top`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LayerShellLayer {
    /// Below everything: a wallpaper.
    Background,
    /// Above the background, below ordinary windows: desktop widgets.
    Bottom,
    /// Above ordinary windows: panels, docks, overlays (the default).
    #[default]
    Top,
    /// Above everything, fullscreen windows included: lock screens,
    /// notifications.
    Overlay,
}

/// The output edges a [`LayerSurface`] is anchored to: any combination,
/// built with `|` (`LayerAnchor::BOTTOM | LayerAnchor::LEFT`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LayerAnchor {
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
}

impl LayerAnchor {
    /// No edge: centred on the output.
    pub const NONE: Self = Self {
        top: false,
        bottom: false,
        left: false,
        right: false,
    };
    pub const TOP: Self = Self {
        top: true,
        ..Self::NONE
    };
    pub const BOTTOM: Self = Self {
        bottom: true,
        ..Self::NONE
    };
    pub const LEFT: Self = Self {
        left: true,
        ..Self::NONE
    };
    pub const RIGHT: Self = Self {
        right: true,
        ..Self::NONE
    };
    /// All four edges: a wallpaper or a kiosk surface, with
    /// [`LayerAxes::BOTH`].
    pub const ALL: Self = Self {
        top: true,
        bottom: true,
        left: true,
        right: true,
    };
}

impl std::ops::BitOr for LayerAnchor {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self {
            top: self.top || rhs.top,
            bottom: self.bottom || rhs.bottom,
            left: self.left || rhs.left,
            right: self.right || rhs.right,
        }
    }
}

/// A [`LayerSurface`]'s distances from the output edges it is anchored to,
/// logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LayerMargins {
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub left: i32,
}

/// What a [`LayerSurface`] does with the space at the edge it is anchored to
/// (the protocol's exclusive zone).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LayerExclusiveZone {
    /// Reserve nothing, and keep clear of the space other surfaces reserve
    /// (the protocol's 0; the default).
    #[default]
    KeepClear,
    /// Reserve nothing, and extend under other surfaces' reserved space (the
    /// protocol's -1): a wallpaper, a full-output overlay.
    Ignore,
    /// Reserve this many logical pixels from the anchored edge, which
    /// ordinary windows (a maximised one) and other `KeepClear` surfaces
    /// then stay out of: a panel's thickness. The compositor honours it only
    /// for a surface anchored to one edge, or to one edge and both of its
    /// neighbours (a bar).
    Reserve(u32),
}

impl LayerExclusiveZone {
    /// The protocol's value.
    pub fn protocol_value(self) -> i32 {
        match self {
            Self::KeepClear => 0,
            Self::Ignore => -1,
            Self::Reserve(px) => i32::try_from(px).unwrap_or(i32::MAX),
        }
    }
}

/// Whether a [`LayerSurface`] takes keyboard focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LayerKeyboard {
    /// Never (the default): a panel of buttons, a wallpaper, an indicator.
    #[default]
    None,
    /// The compositor's usual way, a click. Needs `zwlr_layer_shell_v1`
    /// version 4; below it the surface takes no focus (a warning is logged).
    OnDemand,
    /// All keyboard input while it is mapped in the `Top` or `Overlay`
    /// layer: a launcher, a lock screen.
    Exclusive,
}

/// Axes of a [`LayerSurface`]: [`LayerSurface::compositor_size`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LayerAxes {
    pub width: bool,
    pub height: bool,
}

impl LayerAxes {
    pub const NONE: Self = Self {
        width: false,
        height: false,
    };
    pub const WIDTH: Self = Self {
        width: true,
        height: false,
    };
    pub const HEIGHT: Self = Self {
        width: false,
        height: true,
    };
    pub const BOTH: Self = Self {
        width: true,
        height: true,
    };
}

impl LayerSurface {
    /// The axes the compositor assigns: asked for in
    /// [`compositor_size`](Self::compositor_size) and anchored to both
    /// edges.
    pub fn assigned_axes(&self) -> LayerAxes {
        let a = self.anchor;
        LayerAxes {
            width: self.compositor_size.width && a.left && a.right,
            height: self.compositor_size.height && a.top && a.bottom,
        }
    }
}
