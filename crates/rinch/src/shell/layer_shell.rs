//! Wayland windows as `wlr-layer-shell` surfaces (issues #1523, #2413).
//!
//! An xdg-toplevel cannot refuse keyboard focus, a taskbar entry, or ask to
//! stay above other windows, so on native Wayland a window that asks for that
//! — [`WindowProps::non_activating`], or [`WindowProps::wayland_layer_shell`]
//! `Some(true)` — is given a layer-shell role instead, through rinch's winit
//! fork (`WindowAttributesWayland::with_layer_shell`). Everything else about
//! the window (buffers, scale, input, resize, the renderers) is unchanged.
//!
//! Two configurations, one role:
//!
//! - **An overlay** (the shorthands, #1523; [`LayerRequest`]): rinch picks
//!   the configuration and places the surface.
//!   - **Layer**: `top`, or `overlay` for a window raised above status bars
//!     ([`wants_overlay_layer`]: `WindowProps::level` above `Floating`).
//!   - **Keyboard**: none for a non-activating window, on-demand otherwise.
//!   - **Position**: anchored to the output's top-left corner, with the
//!     position as the top and left margins, in logical pixels relative to
//!     the output. A window with no position yet is not anchored: the
//!     compositor centres it, and the first move reads where that is
//!     ([`centred_position`]).
//!   - **Move / resize**: the compositor has none for a layer surface, so a
//!     drag region and resize edges run a [`Gesture`] that follows the
//!     pointer and sets margins and size.
//! - **An app's own surface** ([`WindowProps::wayland_layer`], #2413): the
//!   app's [`LayerSurface`] exactly, which wins over the shorthands
//!   ([`LayerSpec::for_window`]). Its anchors and margins are the app's, so
//!   rinch runs no gesture on it and never re-anchors it
//!   ([`LayerState::app_placed`]); a change at run time goes through the
//!   fork's setters ([`layer_update`]), and a change of output makes the
//!   surface again.
//!
//! When the compositor has no `zwlr_layer_shell_v1` (GNOME/Mutter) the fork
//! makes an ordinary xdg-toplevel, and the window behaves as before #1523.

pub(crate) use super::layer_gesture::{Gesture, GestureKind};
pub use rinch_core::element::WindowSurfaceKind;
use rinch_core::element::{
    LayerAnchor, LayerAxes, LayerExclusiveZone, LayerKeyboard, LayerMargins, LayerShellLayer,
    LayerSurface, WindowLevel, WindowProps,
};

use super::overlay_window::Backend;
use super::window_geometry::WindowOf;

mod state;
mod surface_kind;

pub(crate) use state::{LayerState, moved_origin};
pub(crate) use surface_kind::{
    forget_surface_kind, publish_surface_kind, published_surface_kind, published_surface_kind_of,
    stale_output_id, surface_kind_of, window_roles_of,
};

/// Whether a window with `props` is a layer surface on `backend`: an app's
/// own [`LayerSurface`] wins over the shorthands.
pub(crate) fn uses_layer_shell(props: &WindowProps, backend: Backend) -> bool {
    backend == Backend::Wayland
        && (props.wayland_layer.is_some()
            || props.wayland_layer_shell.unwrap_or(props.non_activating))
}

/// Whether the window goes in the `overlay` layer (above panels and
/// fullscreen windows) rather than `top`: a level above `Floating` (#1549).
/// `Normal` is in `top` too, since a layer surface is an overlay.
pub(crate) fn wants_overlay_layer(props: &WindowProps) -> bool {
    props.effective_level() > WindowLevel::Floating
}

/// What the layer surface is created with. Pure, so the choice is tested
/// without a compositor; turned into the fork's attributes by
/// `LayerRequest::to_winit`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LayerRequest {
    /// `overlay` layer rather than `top`.
    pub overlay: bool,
    /// On-demand keyboard rather than none.
    pub keyboard: bool,
    /// Top-left position on the output (the margins), logical; `None`:
    /// centred by the compositor.
    pub position: Option<(f64, f64)>,
    /// The output's connector name.
    pub output: Option<String>,
    /// The layer surface's namespace: the app id.
    pub namespace: String,
}

impl LayerRequest {
    /// The request for `props`, at `position`, on `output`.
    pub(crate) fn new(
        props: &WindowProps,
        position: Option<(f64, f64)>,
        output: Option<String>,
        namespace: &str,
    ) -> Self {
        LayerRequest {
            overlay: wants_overlay_layer(props),
            keyboard: !props.non_activating,
            position,
            output,
            namespace: namespace.to_string(),
        }
    }

    /// The overlay as a [`LayerSurface`]: what the shorthands mean in the
    /// protocol's terms.
    pub(crate) fn surface(&self) -> LayerSurface {
        LayerSurface {
            layer: if self.overlay {
                LayerShellLayer::Overlay
            } else {
                LayerShellLayer::Top
            },
            anchor: if self.position.is_some() {
                LayerAnchor::TOP | LayerAnchor::LEFT
            } else {
                LayerAnchor::NONE
            },
            margins: position_margins(self.position.unwrap_or((0.0, 0.0))),
            exclusive_zone: LayerExclusiveZone::KeepClear,
            keyboard: if self.keyboard {
                LayerKeyboard::OnDemand
            } else {
                LayerKeyboard::None
            },
            output: self.output.clone(),
            output_id: None,
            compositor_size: LayerAxes::NONE,
            // The request's own namespace, the app id, is the spec's.
            namespace: None,
        }
    }

    /// The overlay in the fork's terms, as [`LayerSpec::to_winit`] sends it
    /// (the shell goes through [`LayerSpec`]; the tests read this).
    #[cfg(all(freedesktop, test))]
    pub(crate) fn to_winit(&self) -> winit::platform::wayland::LayerShellAttributes {
        surface_to_winit(&self.surface(), &self.namespace)
    }
}

/// The layer surface a window is created as: an overlay's configuration or
/// the app's own (#2413), and its namespace.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LayerSpec {
    pub surface: LayerSurface,
    pub namespace: String,
}

impl LayerSpec {
    /// The layer surface for a window with `props`: its
    /// [`WindowProps::wayland_layer`] when it has one (which wins over the
    /// shorthands), else the overlay at `position`. `output` is an output
    /// chosen since (`set_current_window_output`, or `Some(None)` after the
    /// compositor closed the surface); `None` keeps the configured one.
    /// `app_id` is the window's, the namespace of a surface that names none
    /// ([`LayerSurface::namespace`]); an overlay's is always the app id.
    pub(crate) fn for_window(
        props: &WindowProps,
        position: Option<(f64, f64)>,
        output: Option<Option<String>>,
        app_id: &str,
    ) -> Self {
        match &props.wayland_layer {
            Some(surface) => {
                let mut surface = surface.clone();
                if let Some(output) = output {
                    // The output chosen since replaces the surface's own,
                    // named or by id.
                    surface.output = output;
                    surface.output_id = None;
                }
                let namespace = surface
                    .namespace
                    .clone()
                    .unwrap_or_else(|| app_id.to_string());
                LayerSpec { surface, namespace }
            }
            None => {
                let output = output.unwrap_or_else(|| props.output.clone());
                LayerSpec {
                    surface: LayerRequest::new(props, position, output, app_id).surface(),
                    namespace: app_id.to_string(),
                }
            }
        }
    }

    #[cfg(freedesktop)]
    pub(crate) fn to_winit(&self) -> winit::platform::wayland::LayerShellAttributes {
        warn_unassignable(&self.surface);
        surface_to_winit(&self.surface, &self.namespace)
    }
}

/// Say so when [`LayerSurface::compositor_size`] names an axis the
/// compositor cannot assign ([`unassignable_axes`]).
pub(crate) fn warn_unassignable(surface: &LayerSurface) {
    let unassignable = unassignable_axes(surface);
    if unassignable != LayerAxes::NONE {
        tracing::warn!(
            "LayerSurface::compositor_size {unassignable:?} on an axis not anchored to both of \
             its edges: the protocol allows the compositor's size only there, so the window's \
             own size is used"
        );
    }
}

/// The axes [`LayerSurface::compositor_size`] asks for that the compositor
/// cannot assign: not anchored to both edges.
pub(crate) fn unassignable_axes(surface: &LayerSurface) -> LayerAxes {
    let assigned = surface.assigned_axes();
    LayerAxes {
        width: surface.compositor_size.width && !assigned.width,
        height: surface.compositor_size.height && !assigned.height,
    }
}

/// The top/left margins for a top-left position, logical.
pub(crate) fn position_margins(position: (f64, f64)) -> LayerMargins {
    LayerMargins {
        top: position.1.round() as i32,
        left: position.0.round() as i32,
        right: 0,
        bottom: 0,
    }
}

/// What places a layer surface's top-left at `position` (logical, on its
/// output): anchored top-left, with the position as its margins. The same
/// change [`margins`] and a top-left anchor make one setter at a time, as
/// sets for one commit ([`LayerTurn::send`]).
pub(crate) fn placement_sets(position: (f64, f64)) -> [LayerSet; 2] {
    [
        LayerSet::Anchor(LayerAnchor {
            top: true,
            left: true,
            bottom: false,
            right: false,
        }),
        LayerSet::Margins(position_margins(position)),
    ]
}

/// The top/left margins for a top-left position, in the fork's type.
#[cfg(freedesktop)]
pub(crate) fn margins(position: (f64, f64)) -> winit::platform::wayland::LayerShellMargins {
    winit_margins(position_margins(position))
}

#[cfg(freedesktop)]
fn winit_margins(m: LayerMargins) -> winit::platform::wayland::LayerShellMargins {
    winit::platform::wayland::LayerShellMargins {
        top: m.top,
        right: m.right,
        bottom: m.bottom,
        left: m.left,
    }
}

#[cfg(freedesktop)]
fn winit_anchor(a: LayerAnchor) -> winit::platform::wayland::LayerShellAnchor {
    winit::platform::wayland::LayerShellAnchor {
        top: a.top,
        bottom: a.bottom,
        left: a.left,
        right: a.right,
    }
}

#[cfg(freedesktop)]
fn winit_layer(layer: LayerShellLayer) -> winit::platform::wayland::LayerShellLayer {
    use winit::platform::wayland::LayerShellLayer as L;
    match layer {
        LayerShellLayer::Background => L::Background,
        LayerShellLayer::Bottom => L::Bottom,
        LayerShellLayer::Top => L::Top,
        LayerShellLayer::Overlay => L::Overlay,
    }
}

#[cfg(freedesktop)]
pub(crate) fn winit_keyboard(
    k: LayerKeyboard,
) -> winit::platform::wayland::LayerShellKeyboardInteractivity {
    use winit::platform::wayland::LayerShellKeyboardInteractivity as K;
    match k {
        LayerKeyboard::None => K::None,
        LayerKeyboard::OnDemand => K::OnDemand,
        LayerKeyboard::Exclusive => K::Exclusive,
    }
}

#[cfg(freedesktop)]
fn winit_axes(a: LayerAxes) -> winit::platform::wayland::LayerShellCompositorSize {
    winit::platform::wayland::LayerShellCompositorSize {
        width: a.width,
        height: a.height,
    }
}

/// A [`LayerSurface`] in the fork's terms.
#[cfg(freedesktop)]
pub(crate) fn surface_to_winit(
    surface: &LayerSurface,
    namespace: &str,
) -> winit::platform::wayland::LayerShellAttributes {
    winit::platform::wayland::LayerShellAttributes {
        layer: winit_layer(surface.layer),
        keyboard_interactivity: winit_keyboard(surface.keyboard),
        anchor: winit_anchor(surface.anchor),
        margins: winit_margins(surface.margins),
        exclusive_zone: surface.exclusive_zone.protocol_value(),
        output_name: surface.output.clone(),
        // A Wayland output's id is its `wl_output` global's name, a `u32`.
        output_id: surface
            .output_id
            .and_then(|id| u32::try_from(id.raw()).ok()),
        namespace: namespace.to_string(),
        compositor_size: winit_axes(surface.compositor_size),
    }
}

/// One change to a live layer surface, through the fork's setter for it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum LayerSet {
    Layer(LayerShellLayer),
    Anchor(LayerAnchor),
    Margins(LayerMargins),
    ExclusiveZone(LayerExclusiveZone),
    Keyboard(LayerKeyboard),
    CompositorSize(LayerAxes),
}

/// What `set_current_window_layer` does to a live layer surface (#2413).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum LayerUpdate {
    /// The changes, all in one commit ([`LayerTurn::send`]).
    Apply(Vec<LayerSet>),
    /// Make the surface again: the output changed, which the protocol fixes
    /// when the surface is made (`get_layer_surface`).
    Recreate,
}

/// The update from the live surface's configuration `was` (with the output
/// it is on) to `new`. Pure, so the rule is tested without a compositor.
/// Every change but the output goes to the fork together, in one commit
/// ([`LayerTurn::send`]); it cannot be a protocol error, since the fork
/// sends the size 0 only on an axis anchored to both edges in that commit.
pub(crate) fn layer_update(was: &LayerSurface, new: &LayerSurface) -> LayerUpdate {
    if was.output != new.output || was.output_id != new.output_id {
        return LayerUpdate::Recreate;
    }
    let mut sets = Vec::new();
    if was.layer != new.layer {
        sets.push(LayerSet::Layer(new.layer));
    }
    if was.anchor != new.anchor {
        sets.push(LayerSet::Anchor(new.anchor));
    }
    if was.margins != new.margins {
        sets.push(LayerSet::Margins(new.margins));
    }
    if was.exclusive_zone != new.exclusive_zone {
        sets.push(LayerSet::ExclusiveZone(new.exclusive_zone));
    }
    if was.keyboard != new.keyboard {
        sets.push(LayerSet::Keyboard(new.keyboard));
    }
    if was.compositor_size != new.compositor_size {
        sets.push(LayerSet::CompositorSize(new.compositor_size));
    }
    LayerUpdate::Apply(sets)
}

/// A live layer surface's namespace, which the protocol fixes when the
/// surface is made (#2821): one per window, kept across its surfaces.
///
/// A refusal is warned of once for as long as the window's surface keeps one
/// name: once for a surface made as `dock`, however often a live `dock` is
/// asked to change; again after the window was renamed while hidden and
/// made as `desktop`, since that surface is another one. A surface made
/// again under the kept name (a new output) is the same name, and stays
/// warned of.
#[derive(Debug, Default)]
pub(crate) struct NamespaceKept {
    /// The namespace of the surface a refusal was last warned of on.
    warned_for: Option<String>,
}

impl NamespaceKept {
    /// `new`, given to the live surface made with `was`, takes `was`'s
    /// namespace whatever it named. The warning to log when it named a
    /// different one, each read as the surface would be made with it (its
    /// own, else `app_id`), the first time for a surface made under that
    /// namespace; `None` after that, and when it named the same. Pure, so
    /// the rule is tested without a compositor.
    pub(crate) fn keep(
        &mut self,
        was: &LayerSurface,
        new: &mut LayerSurface,
        app_id: &str,
    ) -> Option<String> {
        let kept = was.namespace.as_deref().unwrap_or(app_id);
        let asked = new.namespace.as_deref().unwrap_or(app_id);
        let refused = kept != asked;
        let warning = (refused && self.warned_for.as_deref() != Some(kept)).then(|| {
            format!(
                "LayerSurface::namespace {asked:?} given to a live layer surface is ignored: \
                 the protocol fixes it when the surface is made, so it stays {kept:?}"
            )
        });
        if refused {
            self.warned_for = Some(kept.to_string());
        }
        new.namespace.clone_from(&was.namespace);
        warning
    }
}

/// The changes in the fork's terms: one [`LayerShellChanges`] carrying every
/// one of them, so they reach the compositor in one commit.
///
/// [`LayerShellChanges`]: winit::platform::wayland::LayerShellChanges
#[cfg(freedesktop)]
pub(crate) fn winit_changes(sets: &[LayerSet]) -> winit::platform::wayland::LayerShellChanges {
    let mut changes = winit::platform::wayland::LayerShellChanges::default();
    for set in sets {
        match *set {
            LayerSet::Layer(l) => changes.layer = Some(winit_layer(l)),
            LayerSet::Anchor(a) => changes.anchor = Some(winit_anchor(a)),
            LayerSet::Margins(m) => changes.margins = Some(winit_margins(m)),
            LayerSet::ExclusiveZone(z) => changes.exclusive_zone = Some(z.protocol_value()),
            LayerSet::Keyboard(k) => changes.keyboard_interactivity = Some(winit_keyboard(k)),
            LayerSet::CompositorSize(c) => changes.compositor_size = Some(winit_axes(c)),
        }
    }
    changes
}

/// What one turn sends to a layer surface (#2464): the changes its native
/// events staged and the size they asked for, as **one** request to the
/// fork, which is one commit. The layer-shell state is double-buffered, so
/// the compositor goes from the old configuration to the new one with no
/// state in between, whatever order the app asked in.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum LayerTurn {
    /// Nothing staged: nothing is sent.
    Nothing,
    /// A size alone: `request_surface_size`, which commits its `set_size`.
    Size(winit::dpi::Size),
    /// Layer changes, with the turn's size when it asked for one:
    /// `set_layer_shell_changes_and_size`. Not the changes and then the
    /// size: the fork commits a layer surface's size request when it is
    /// made, so that would be two commits.
    Changes(Vec<LayerSet>, Option<winit::dpi::Size>),
}

impl LayerTurn {
    /// The turn of `sets` (in the order asked) and `size` (the newest asked).
    pub(crate) fn of(sets: Vec<LayerSet>, size: Option<winit::dpi::Size>) -> Self {
        match (sets.is_empty(), size) {
            (true, None) => Self::Nothing,
            (true, Some(size)) => Self::Size(size),
            (false, size) => Self::Changes(sets, size),
        }
    }

    /// Send the turn to the live `window`, in its one request. Answers what
    /// `request_surface_size` answers: the new physical size when the size
    /// was applied at once (winit sends no `SurfaceResized` for it), `None`
    /// when there was none to apply, or it is held behind a request in
    /// flight (its `SurfaceResized` comes then).
    pub(crate) fn send(
        self,
        window: &dyn winit::window::Window,
    ) -> Option<winit::dpi::PhysicalSize<u32>> {
        match self {
            Self::Nothing => None,
            Self::Size(size) => window.request_surface_size(size),
            #[cfg(freedesktop)]
            Self::Changes(sets, size) => {
                use winit::platform::wayland::WindowExtWayland;
                window.set_layer_shell_changes_and_size(winit_changes(&sets), size)
            }
            // No layer shell: only the size means anything.
            #[cfg(not(freedesktop))]
            Self::Changes(_, size) => size.and_then(|size| window.request_surface_size(size)),
        }
    }
}

/// Where a compositor-centred surface of `size` sits on an output of
/// `output` size (both logical): the start of a move from that state.
pub(crate) fn centred_position(output: (f64, f64), size: (f64, f64)) -> (f64, f64) {
    (
        ((output.0 - size.0) / 2.0).max(0.0).round(),
        ((output.1 - size.1) / 2.0).max(0.0).round(),
    )
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod spec_tests;
