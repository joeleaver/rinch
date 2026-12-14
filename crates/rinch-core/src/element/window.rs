//! Window and popup-window properties: [`WindowProps`] and the types its
//! fields take (the layer-shell ones are in `layer_shell`).

use std::sync::Arc;

use super::{ContentSizing, LayerSurface};

/// Callback invoked when the window close button is pressed.
///
/// Return `true` to proceed with closing (exit), or `false` to cancel
/// the close (e.g., to hide the window to the system tray instead).
///
/// # Example
///
/// ```ignore
/// let on_close: CloseRequestCallback = Arc::new(|| {
///     hide_current_window();
///     false // Don't exit, just hide
/// });
/// ```
pub type CloseRequestCallback = Arc<dyn Fn() -> bool + Send + Sync>;

/// What kind of surface a window got (issue #1523): see
/// [`WindowProps::wayland_layer_shell`] and `current_window_surface_kind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WindowSurfaceKind {
    /// An ordinary window: a Windows, macOS or X11 window, or a Wayland
    /// xdg-toplevel.
    Toplevel,
    /// A Wayland `wlr-layer-shell` surface.
    LayerShell,
}

/// Properties for the Window component.
#[derive(Clone)]
pub struct WindowProps {
    pub title: String,
    pub width: u32,
    pub height: u32,
    /// The outer top-left on the desktop, logical pixels; the system places
    /// the window when `None`. Taken only where a grip of the window's top
    /// (its title bar, what moves it: 64 x 12 logical pixels, or all of a
    /// smaller window) would be on the connected monitors, so a position
    /// saved on a monitor since unplugged never opens the window out of
    /// reach. On a desktop whose monitors have different scales, the position
    /// is read in the scale of the monitor it falls on, as
    /// `current_window_position` gives it. Ignored on Wayland, except by a
    /// layer-shell window.
    pub x: Option<i32>,
    pub y: Option<i32>,
    /// The monitor `x`/`y` is on, by the platform's name for it (what
    /// `rinch::windows::current_window_restore` answers with the position).
    /// On a desktop whose monitors have different scales a logical position
    /// can name a point on two of them; this monitor is tried first, then
    /// every monitor as without it. Ignored when no connected monitor has
    /// the name.
    pub monitor: Option<String>,
    /// Whether the window is a `wlr-layer-shell` surface on native Wayland
    /// (issue #1523): `None` (the default) makes it one when it is
    /// [`non_activating`](Self::non_activating); `Some(true)` makes any window
    /// one (a focusable overlay: its keyboard is then on-demand);
    /// `Some(false)` never. A shorthand for an overlay's configuration;
    /// [`wayland_layer`](Self::wayland_layer) asks for any other, and wins
    /// when both are given.
    ///
    /// A layer surface is how a Wayland overlay refuses keyboard focus, stays
    /// off the taskbar and above other windows. It has no server decorations,
    /// title bar, minimize, maximize or compositor move/resize: a drag region
    /// (`data-drag-window`, `start_window_drag`) and resize edges
    /// (`resize_inset`, `start_window_resize`) move and resize it through its
    /// margins instead. Its position is relative to its output (see
    /// [`output`](Self::output)). KWin, wlroots compositors (sway, labwc),
    /// Hyprland, niri and COSMIC support it; **GNOME/Mutter does not**, and
    /// there the window is an ordinary xdg-toplevel as before (a warning is
    /// logged, and `current_window_surface_kind()` answers `Toplevel`).
    /// A layer surface has no taskbar entry, so it also does what
    /// [`skip_taskbar`](Self::skip_taskbar) asks, which an xdg-toplevel
    /// cannot. Ignored on X11 (`App::prefer_x11` wins), Windows and macOS.
    pub wayland_layer_shell: Option<bool>,
    /// The whole `wlr-layer-shell` role (issue #2413): on native Wayland,
    /// `Some` makes the window a layer surface with exactly this
    /// configuration — layer, anchors, margins, exclusive zone, keyboard,
    /// output and compositor-assigned size ([`LayerSurface`]) — for a panel,
    /// a dock, a wallpaper, a kiosk or signage surface.
    ///
    /// **It wins over the overlay shorthands.** With `Some`, the window is a
    /// layer surface even when [`wayland_layer_shell`](Self::wayland_layer_shell)
    /// is `Some(false)`; its keyboard is [`LayerSurface::keyboard`] whatever
    /// [`non_activating`](Self::non_activating) says (which still applies on
    /// X11, Windows and macOS); [`level`](Self::level) does not change its
    /// layer, `x`/`y` are not its margins, and [`output`](Self::output) is
    /// ignored for [`LayerSurface::output`]. `None` (the default) leaves the
    /// shorthands as they were.
    ///
    /// The app places such a surface itself, by its anchors and margins:
    /// rinch runs no move or resize gesture on it (`data-drag-window`,
    /// `resize_inset`, `start_window_drag`, `start_window_resize` do nothing)
    /// and `set_current_window_position` is ignored; change it at run time
    /// with `set_current_window_layer`. `set_current_window_size` and
    /// `width`/`height` set the size on the axes the compositor does not
    /// assign. Where the compositor has no layer shell (GNOME/Mutter) the
    /// window is an ordinary xdg-toplevel of `width` x `height`, with one
    /// warning, as for an overlay. Ignored on X11, Windows and macOS.
    pub wayland_layer: Option<LayerSurface>,
    /// The output (monitor) a Wayland layer-shell window is shown on, by its
    /// connector name (`DP-1`, `eDP-1`, `HDMI-A-1`). `None` lets the
    /// compositor choose (usually the focused output). Change it at run time
    /// with `set_current_window_output`. Ignored by every other kind of
    /// window (issue #1523), and by a window with
    /// [`wayland_layer`](Self::wayland_layer), whose surface names its own.
    pub output: Option<String>,
    /// Size the window by its content (default `None`): the window takes the
    /// size its content lays out to, up to [`ContentSizing`]'s maximum, and
    /// follows it as the content changes; content that wants more scrolls
    /// inside the window. **It wins over `width`/`height`**, which are not
    /// used for the size; they are only the maximum's last resort, when no
    /// output is listed.
    ///
    /// Meant for a layer surface whose size is its content's (a
    /// notification, an on-screen display), and works on any window: where a
    /// layer surface falls back to an xdg-toplevel, or on X11, Windows and
    /// macOS, the window asks for its content's size and the window manager
    /// decides. On a layer surface, an axis
    /// [`LayerSurface::compositor_size`] assigns is the compositor's, and the
    /// content fills it; with both axes assigned there is nothing left to
    /// size, and this is ignored (with a warning).
    ///
    /// The content is measured at the scale the window's surface starts at
    /// (its output's), so its first frame is its content's size. When a
    /// shown window moves to an output of another scale, its content is
    /// measured again there, and its size asked for once if the logical size
    /// moved.
    pub size_to_content: Option<ContentSizing>,
    /// The smallest inner (content) size the window may be resized to,
    /// `(width, height)` in **CSS pixels** (issue #3296): the size the
    /// app's layout needs, so it follows the app's zoom
    /// (`rinch::window::set_zoom`) as well as the display's scale. At zoom
    /// 0.9 a minimum of 1180 x 1060 keeps the window at least 1062 x 954 of
    /// the display's logical pixels. `None` (the default) sets none.
    ///
    /// Held by the window manager for the window's own frame and by rinch
    /// for its own resize paths: the resize edges of a borderless window
    /// (`resize_inset`, `start_window_resize`), `set_current_window_size`,
    /// the size the window comes back at after a hide, and a window made
    /// smaller than it (`width`/`height` are raised to it). Change it while
    /// the window is open with `rinch::windows::set_current_window_min_size`
    /// or `WindowHandle::set_min_size`.
    ///
    /// Where it and [`max_size`](Self::max_size) disagree on an axis, the
    /// minimum wins, as CSS's `min-width` wins over `max-width`. A limit
    /// with a value that is not finite or is negative is ignored (with a
    /// warning). On Wayland it is a hint to the compositor
    /// (`xdg_toplevel.set_min_size`), as every size there is. Ignored by a
    /// window [sized by its content](Self::size_to_content), whose
    /// [`ContentSizing`] has its own maximum, and on the web (the browser
    /// owns the window) and Android.
    pub min_size: Option<(f32, f32)>,
    /// The largest inner (content) size the window may be resized to, CSS
    /// pixels: [`min_size`](Self::min_size)'s counterpart, with the same
    /// units, zoom, places it is held and exceptions. Change it while the
    /// window is open with `rinch::windows::set_current_window_max_size` or
    /// `WindowHandle::set_max_size`.
    pub max_size: Option<(f32, f32)>,
    pub borderless: bool,
    pub resizable: bool,
    pub transparent: bool,
    /// Keep the window above ordinary windows: [`WindowLevel::Floating`].
    /// [`WindowProps::level`] chooses a higher level; this never lowers one
    /// ([`WindowProps::effective_level`]).
    pub always_on_top: bool,
    /// Whether the window first appears maximized (default `false`), at
    /// `width` x `height` (and `x`/`y`) when it is restored. With
    /// `rinch::windows::current_window_restore` read at exit, it brings a
    /// window back as the person left it.
    pub maximized: bool,
    /// Whether the window is on screen when the app starts (default `true`).
    ///
    /// `false` starts the app with no window shown — a tray-only app whose
    /// window (settings, say) appears only on `show_current_window()`. The root
    /// component is mounted at startup either way, at the window's size, so
    /// its effects and stores run while it is hidden; showing it creates the
    /// OS window over that same document. Desktop only (issue #1520).
    pub visible: bool,
    /// The inset from window edges where resize handles are active (in logical pixels).
    ///
    /// For transparent/borderless windows, this should match the CSS padding/margin
    /// used for shadow effects. The resize hit area extends from the window edge
    /// inward by this amount, plus a small grab extension into visible content.
    ///
    /// Set to `None` to disable custom resize handles (use native window chrome).
    /// Default is `Some(8.0)` for borderless windows.
    pub resize_inset: Option<f32>,
    /// PNG data for the window icon (use `include_bytes!`).
    ///
    /// Sets the icon shown in the taskbar and title bar on Windows and Linux (X11).
    /// On Wayland, a `.desktop` file is auto-generated using the `app_id`.
    /// On macOS this is a no-op (use an app bundle with `.icns` instead).
    ///
    /// ```rust,ignore
    /// icon: Some(include_bytes!("../assets/icon.png")),
    /// ```
    pub icon: Option<&'static [u8]>,
    /// Application ID for desktop integration (Linux).
    ///
    /// On Wayland, this sets the `app_id` used by compositors to match `.desktop` files.
    /// On X11, this sets the `WM_CLASS` (instance and class). When not set,
    /// Wayland gets the executable's file name and X11 keeps winit's default
    /// `WM_CLASS` (`argv[0]`'s file name).
    pub app_id: Option<String>,
    /// Callback invoked when the window close button (X) is pressed.
    ///
    /// Return `true` to proceed with closing, or `false` to cancel.
    /// This enables "minimize to tray" patterns where clicking X hides
    /// the window instead of exiting.
    ///
    /// If `None`, the default behavior is to exit the application.
    pub on_close_requested: Option<CloseRequestCallback>,
    /// When true, menu items render inline in the titlebar (VS Code style)
    /// instead of on a separate row below the titlebar.
    pub menu_in_titlebar: bool,
    /// Never take keyboard focus or activation: not when the window is
    /// created, not when it is shown, and not when it is clicked (issue
    /// #1519). For an overlay that sits over another application while the
    /// user keeps typing there — a status pill, a HUD. Pointer clicks still
    /// reach the window's DOM, so it can have buttons; keystrokes do not, so
    /// a text field in it cannot be typed into.
    ///
    /// Windows: `WS_EX_NOACTIVATE` and `WM_MOUSEACTIVATE` → `MA_NOACTIVATE`.
    /// macOS: a non-activating `NSPanel` that does not become key on a click.
    /// X11: `WM_HINTS.input = False`. Wayland: a `wlr-layer-shell` surface
    /// with no keyboard interactivity (issue #1523; see
    /// [`wayland_layer_shell`](Self::wayland_layer_shell)), on compositors
    /// that support it — not GNOME, where it has no effect (a warning is
    /// logged) and `App::prefer_x11(true)` (XWayland) is the way.
    pub non_activating: bool,
    /// Let pointer events pass through to the window underneath. Change it
    /// at run time with `set_click_through_current_window`; the state is kept
    /// across hide/show. Windows, macOS and Wayland through winit's hit test;
    /// on X11 rinch sets an empty input shape itself. While it is on, it
    /// wins over [`input_region`](Self::input_region): the window takes no
    /// pointer input anywhere.
    pub click_through: bool,
    /// Where the window takes pointer input (issue #2741): everywhere (the
    /// default), nowhere, only where its content paints, or only over marked
    /// elements. For a transparent overlay whose gaps and rounded corners
    /// should let clicks through to the window below. See [`InputRegion`].
    /// Change it at run time with `set_input_region_current_window` or
    /// `WindowHandle::set_input_region`.
    pub input_region: InputRegion,
    /// Keep the window off the taskbar (and, on Windows, out of Alt+Tab).
    /// Windows: `WS_EX_TOOLWINDOW`. X11: `_NET_WM_STATE_SKIP_TASKBAR` and
    /// `_SKIP_PAGER`. macOS: nothing to do — a window has no Dock entry of its
    /// own; since #1549 it keeps the window out of window cycling (Cmd-`)
    /// and Mission Control (`ignoresCycle`, `stationary`). **Wayland: no
    /// effect.**
    pub skip_taskbar: bool,
    /// How high the window sits among other windows (issue #1549). `Normal`
    /// (the default) is an ordinary window; `always_on_top: true` is
    /// [`WindowLevel::Floating`]. Only macOS tells the three raised levels
    /// apart; see [`WindowLevel`] for each platform.
    pub level: WindowLevel,
    /// Show the window on every workspace (macOS Space, X11 desktop),
    /// including the Space of another app's fullscreen window (issue #1549).
    /// macOS: `canJoinAllSpaces` and `fullScreenAuxiliary`. X11:
    /// `_NET_WM_DESKTOP = 0xFFFFFFFF` and `_NET_WM_STATE_STICKY`. **Windows
    /// and Wayland: no effect** (Windows has no public API that pins a
    /// window to every virtual desktop).
    pub visible_on_all_workspaces: bool,
    /// When a software-rendered window gives back its spare presentation
    /// buffer after it stops drawing (issue #2843): by default
    /// [`IdleTrim::DEFAULT`] (2 s) after its last frame. See [`IdleTrim`].
    pub idle_trim: IdleTrim,
}

/// When a software-rendered window drops the buffers it presents with, once
/// it has stopped drawing: [`WindowProps::idle_trim`] (issue #2843).
///
/// The software renderer presents through two full-size shared-memory
/// buffers per window, one the compositor shows and one rinch draws the next
/// frame into: 31.6 MiB each at 3840 x 2160. A window that has drawn nothing
/// for the idle period gives both back, and the compositor keeps showing the
/// last frame. The app no longer holds either buffer. A compositor may keep
/// the last frame's buffer mapped until the surface's next commit (KWin and
/// wlroots' pixman renderer do), so on those only the spare buffer's memory
/// is freed system-wide; wlroots' GLES renderer keeps a copy of its own and
/// both are freed. Its next frame allocates them again: the first write to
/// fresh memory costs that frame, and the one after it, about 10 ms more to
/// present at 3840 x 2160. Nothing else changes, since every present copies
/// the whole frame: there is no damage history to lose.
///
/// [`Never`](Self::Never) keeps them for an app that draws in bursts more
/// than the period apart and would rather not pay that. Applies to the
/// software renderer on Wayland; elsewhere, and on the GPU renderer, it has
/// no effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IdleTrim {
    /// Give the buffers back once the window has drawn nothing for this
    /// long.
    After(std::time::Duration),
    /// Keep them for as long as the window is shown.
    Never,
}

impl IdleTrim {
    /// The default: two seconds after the last frame.
    pub const DEFAULT: Self = Self::After(std::time::Duration::from_secs(2));

    /// The idle period, or `None` for [`Never`](Self::Never).
    pub fn period(self) -> Option<std::time::Duration> {
        match self {
            Self::After(period) => Some(period),
            Self::Never => None,
        }
    }
}

impl Default for IdleTrim {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl WindowProps {
    /// The level the window is created at: [`WindowProps::level`], raised to
    /// [`WindowLevel::Floating`] by `always_on_top`.
    pub fn effective_level(&self) -> WindowLevel {
        if self.always_on_top && self.level == WindowLevel::Normal {
            WindowLevel::Floating
        } else {
            self.level
        }
    }
}

/// The attribute that marks an element's border box as part of its window's
/// input region ([`InputRegion`]): `data-input-region`. Any value but `none`
/// marks it in; `none` takes the element's subtree out of an
/// [`InputRegion::Painted`] region.
pub const INPUT_REGION_ATTRIBUTE: &str = "data-input-region";

/// Where a window takes pointer input: [`WindowProps::input_region`] (issue
/// #2741).
///
/// Outside the region the pointer goes to whatever is below the window, as if
/// the window were not there. The region follows the content: it is computed
/// after layout, in the frame whose layout it comes from, and sent to the
/// windowing system only when it changed. An empty region is empty, not the
/// whole window: a [`Painted`](Self::Painted) window with nothing painted
/// takes no input at all.
///
/// The region is a set of rectangles (what Wayland and X11 regions are), each
/// the border box of an element as it is painted: moved by scrolling, the
/// bounding box of a transformed box, cut by the `overflow` clips around it.
/// A `border-radius` corner is approximated by a few rectangles stepping in
/// along the curve, so a click a pixel or two outside a rounded corner can
/// still land on the window.
///
/// | | how it is applied |
/// |---|---|
/// | Wayland | `wl_surface.set_input_region`, in the commit of the frame it was computed from |
/// | X11 | the window's `ShapeInput` region (XFixes) |
/// | Windows, macOS | **no OS region**: the window takes the pointer everywhere, and rinch drops a press outside the region instead of dispatching it, so it reaches neither the window's content nor the window below |
///
/// [`All`](Self::All) and [`None`](Self::None) work everywhere, as
/// [`WindowProps::click_through`] does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InputRegion {
    /// The whole window takes pointer input (the default).
    #[default]
    All,
    /// Nothing: every pointer event goes to the window below, as with
    /// [`WindowProps::click_through`].
    None,
    /// The border boxes of the elements that paint something: a background
    /// colour or image, a visible border, text (each line's extent), an image,
    /// an SVG, a form control, a render surface. A transparent box that only
    /// holds others is not in it, nor is a box shadow or an outline, nor
    /// anything `visibility: hidden` or `pointer-events: none`.
    ///
    /// An element marked with [`INPUT_REGION_ATTRIBUTE`] is in it whether it
    /// paints or not, and `data-input-region="none"` takes an element and
    /// everything in it out (a marked element inside still counts).
    ///
    /// It follows animations: a transition or animation of `transform` moves
    /// the region with each frame, and a background or border colour fading
    /// in from transparent joins it at its first frame with any alpha. For
    /// anything animated, marking the box is still the robust choice: its
    /// border box is in from the first frame, whatever it paints.
    ///
    /// Not counted: an inline element's background padding above or below
    /// its line, and a scroller's scrollbars outside the boxes and lines that
    /// hold them. Counted although nothing shows: text whose colour is
    /// transparent (lines are counted, not pixels).
    Painted,
    /// Only the border boxes of the elements marked with
    /// [`INPUT_REGION_ATTRIBUTE`] (`data-input-region`, any value but `none`).
    Marked,
}

/// How high a window sits among other windows: [`WindowProps::level`]
/// (issue #1549).
///
/// The names are macOS's window levels, the one platform with several. On
/// the others every raised level is the platform's one "above" state:
///
/// | | `Floating` | `StatusBar` | `ScreenSaver` |
/// |---|---|---|---|
/// | macOS | `NSFloatingWindowLevel` (3) | `NSStatusWindowLevel` (25), above the menu bar | `NSScreenSaverWindowLevel` (1000), above nearly everything |
/// | Windows | `HWND_TOPMOST` | `HWND_TOPMOST` | `HWND_TOPMOST` |
/// | X11 | `_NET_WM_STATE_ABOVE` | `_NET_WM_STATE_ABOVE` | `_NET_WM_STATE_ABOVE` |
/// | Wayland (layer-shell window) | `top` layer | `overlay` layer | `overlay` layer |
/// | Wayland (xdg-toplevel) | no effect | no effect | no effect |
///
/// On native Wayland a level places a `wlr-layer-shell` window (#1523: a
/// `non_activating` one, or `WindowProps::wayland_layer_shell: Some(true)`):
/// `Normal` is in the `top` layer too. An xdg-toplevel cannot ask for any.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum WindowLevel {
    /// An ordinary window (the default).
    #[default]
    Normal,
    /// Above ordinary windows. What `always_on_top: true` asks for.
    Floating,
    /// Above floating windows and, on macOS, above the menu bar and the Dock.
    StatusBar,
    /// Above everything the system lets an app go above.
    ScreenSaver,
}

impl Default for WindowProps {
    fn default() -> Self {
        Self {
            title: String::from("Rinch Window"),
            width: 800,
            height: 600,
            x: None,
            y: None,
            wayland_layer_shell: None,
            wayland_layer: None,
            output: None,
            size_to_content: None,
            min_size: None,
            max_size: None,
            borderless: false,
            resizable: true,
            transparent: false,
            always_on_top: false,
            maximized: false,
            monitor: None,
            visible: true,
            resize_inset: None,
            icon: None,
            app_id: None,
            on_close_requested: None,
            menu_in_titlebar: false,
            non_activating: false,
            click_through: false,
            input_region: InputRegion::All,
            skip_taskbar: false,
            level: WindowLevel::Normal,
            visible_on_all_workspaces: false,
            idle_trim: IdleTrim::DEFAULT,
        }
    }
}

impl std::fmt::Debug for WindowProps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowProps")
            .field("title", &self.title)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("maximized", &self.maximized)
            .field("monitor", &self.monitor)
            .field("wayland_layer_shell", &self.wayland_layer_shell)
            .field("wayland_layer", &self.wayland_layer)
            .field("output", &self.output)
            .field("size_to_content", &self.size_to_content)
            .field("min_size", &self.min_size)
            .field("max_size", &self.max_size)
            .field("borderless", &self.borderless)
            .field("transparent", &self.transparent)
            .field("non_activating", &self.non_activating)
            .field("click_through", &self.click_through)
            .field("input_region", &self.input_region)
            .field("skip_taskbar", &self.skip_taskbar)
            .field("level", &self.level)
            .field("visible_on_all_workspaces", &self.visible_on_all_workspaces)
            .field("idle_trim", &self.idle_trim)
            .field(
                "on_close_requested",
                &self.on_close_requested.as_ref().map(|_| "Fn() -> bool"),
            )
            .finish()
    }
}
