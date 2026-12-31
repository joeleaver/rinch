//! Popover component.
//!
//! Positioned popup content relative to a target element.

use std::rc::Rc;

use rinch_core::Component;
use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::reactive::Effect;

/// A reactive `opened` getter, spelled as `Modal`, `Drawer` and `DropdownMenu`
/// spell theirs.
pub type ReactiveBool = Rc<dyn Fn() -> bool>;

/// The class the open state adds to a popover's root.
const OPENED_CLASS: &str = "rinch-popover--opened";

/// Popover position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PopoverPosition {
    Top,
    TopStart,
    TopEnd,
    #[default]
    Bottom,
    BottomStart,
    BottomEnd,
    Left,
    LeftStart,
    LeftEnd,
    Right,
    RightStart,
    RightEnd,
}

impl PopoverPosition {
    /// The position as the `position` prop spells it (`"bottom-start"`), and
    /// as `on_position_change` reports it.
    pub fn name(&self) -> &'static str {
        self.class_name()
            .strip_prefix("rinch-popover--")
            .unwrap_or_default()
    }

    pub fn class_name(&self) -> &'static str {
        match self {
            PopoverPosition::Top => "rinch-popover--top",
            PopoverPosition::TopStart => "rinch-popover--top-start",
            PopoverPosition::TopEnd => "rinch-popover--top-end",
            PopoverPosition::Bottom => "rinch-popover--bottom",
            PopoverPosition::BottomStart => "rinch-popover--bottom-start",
            PopoverPosition::BottomEnd => "rinch-popover--bottom-end",
            PopoverPosition::Left => "rinch-popover--left",
            PopoverPosition::LeftStart => "rinch-popover--left-start",
            PopoverPosition::LeftEnd => "rinch-popover--left-end",
            PopoverPosition::Right => "rinch-popover--right",
            PopoverPosition::RightStart => "rinch-popover--right-start",
            PopoverPosition::RightEnd => "rinch-popover--right-end",
        }
    }
}

impl std::str::FromStr for PopoverPosition {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().replace('-', "_").as_str() {
            "top" => Ok(PopoverPosition::Top),
            "top_start" | "topstart" => Ok(PopoverPosition::TopStart),
            "top_end" | "topend" => Ok(PopoverPosition::TopEnd),
            "bottom" => Ok(PopoverPosition::Bottom),
            "bottom_start" | "bottomstart" => Ok(PopoverPosition::BottomStart),
            "bottom_end" | "bottomend" => Ok(PopoverPosition::BottomEnd),
            "left" => Ok(PopoverPosition::Left),
            "left_start" | "leftstart" => Ok(PopoverPosition::LeftStart),
            "left_end" | "leftend" => Ok(PopoverPosition::LeftEnd),
            "right" => Ok(PopoverPosition::Right),
            "right_start" | "rightstart" => Ok(PopoverPosition::RightStart),
            "right_end" | "rightend" => Ok(PopoverPosition::RightEnd),
            _ => Err(()),
        }
    }
}

/// A popover for displaying content relative to a target.
///
/// # Example
///
/// ```ignore
/// let show_popover = Signal::new(false);
///
/// rsx! {
///     Popover { opened: show_popover.get(), position: "bottom",
///         PopoverTarget {
///             Button { onclick: move || show_popover.update(|v| *v = !*v),
///                 "Toggle Popover"
///             }
///         }
///         PopoverDropdown {
///             Text { "Popover content here" }
///         }
///     }
/// }
/// ```
pub struct Popover {
    /// Whether the popover is open.
    pub opened: bool,
    /// Reactive opened getter - use this for fine-grained updates.
    /// When provided, the popover's dismissal tracks the signal automatically.
    pub opened_fn: Option<ReactiveBool>,
    /// Position relative to target.
    pub position: String,
    /// Offset from target in pixels.
    pub offset: Option<i32>,
    /// Border radius.
    pub radius: String,
    /// Whether popover has shadow.
    pub shadow: String,
    /// Whether to show arrow pointing to target.
    pub with_arrow: bool,
    /// Arrow size in pixels.
    pub arrow_size: Option<f32>,
    /// Arrow offset from edge.
    pub arrow_offset: Option<f32>,
    /// Whether a press outside the popover (its target and dropdown) closes
    /// it.
    pub close_on_click_outside: bool,
    /// Whether that outside press still reaches what it landed on (#2168).
    /// `true` (the default) is a browser's `popover="auto"` light dismiss and
    /// Mantine's `Popover`: the popover closes on the press, and the press,
    /// its focus change and its click go on to the element under the pointer;
    /// nothing covers the page, so hover keeps working too. `false` puts an
    /// invisible backdrop over the page while open, which takes the press:
    /// the first click outside only closes the popover.
    pub outside_press_passthrough: bool,
    /// Whether pressing Escape closes popover.
    pub close_on_escape: bool,
    /// Width of the dropdown.
    pub width: String,
    /// Z-index for the popover.
    pub z_index: Option<i32>,
    /// Whether to trap focus: Tab circles inside the popover's root (its
    /// target and dropdown) while it is open. The keyboard then always goes
    /// back on close, whatever `return_focus` says.
    pub trap_focus: bool,
    /// Where the keyboard goes when the popover opens (#2168):
    /// - `"auto"` (or empty, the default): to the dropdown's first
    ///   `autofocus` element, and nowhere when it has none, as a browser's
    ///   `popover` does;
    /// - `"first"`: as a dialog does — to the first `autofocus` element, else
    ///   the dropdown's first focusable one;
    /// - `"none"`: it stays where it is.
    pub initial_focus: String,
    /// Whether the keyboard goes back to what had it before the popover
    /// opened when it closes (#2168), as a browser's popover returns it: only
    /// while the focus is inside the popover, or nowhere, so a close by a
    /// press on another field leaves the focus there. Default `true`.
    pub return_focus: bool,
    /// Whether the dropdown opens on the opposite side when it does not fit
    /// on its own and fits there. Default `true`, as Chrome's own popups and
    /// Mantine's `Popover` do; `false` keeps it on `position`'s side (CSS
    /// anchor positioning's default), capped to the room there when it is a
    /// top or bottom one.
    pub flip: bool,
    /// Whether the dropdown is moved back inside the window along its
    /// target's edge when it runs past the window's edge. Default `true`;
    /// `false` keeps it aligned with the target as `position` says.
    pub shift: bool,
    /// The space a shift or a cap keeps from the window's edge, in px.
    /// Default 8.
    pub collision_padding: Option<f32>,
    /// Whether the dropdown is capped to the room it has on both axes
    /// (#3662), as Floating UI's `size` middleware caps it: in width on a
    /// left or right side as a top or bottom one is in height, and on the
    /// cross axis to the window less `collision_padding` at both ends. What
    /// no longer fits scrolls. Default `false`: only a top or bottom
    /// dropdown that fits on neither side is capped, in height.
    pub auto_size: bool,
    /// Called with the position the dropdown is placed at whenever it is
    /// not the one it was last placed at, `position` before the first
    /// (#3662): `"top-start"` after a `"bottom-start"` dropdown flips up, and
    /// `"bottom-start"` again when it flips back. Mantine's
    /// `onPositionChange`. Spelled as `position` is, with the alignment
    /// kept.
    pub on_position_change: Option<rinch_core::ValueCallback<String>>,
    /// Callback when the popover should close.
    ///
    /// Both dismissal props need somewhere to send the request: a `Popover`
    /// with no `onclose` cannot close itself, so `close_on_escape` and
    /// `close_on_click_outside` are no-ops without it (issue #474).
    pub onclose: Option<rinch_core::Callback>,
}

impl std::fmt::Debug for Popover {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Popover")
            .field("opened", &self.opened)
            .field("opened_fn", &self.opened_fn.as_ref().map(|_| "<reactive>"))
            .field("position", &self.position)
            .field("offset", &self.offset)
            .field("radius", &self.radius)
            .field("shadow", &self.shadow)
            .field("with_arrow", &self.with_arrow)
            .field("arrow_size", &self.arrow_size)
            .field("arrow_offset", &self.arrow_offset)
            .field("close_on_click_outside", &self.close_on_click_outside)
            .field("outside_press_passthrough", &self.outside_press_passthrough)
            .field("close_on_escape", &self.close_on_escape)
            .field("width", &self.width)
            .field("z_index", &self.z_index)
            .field("trap_focus", &self.trap_focus)
            .field("initial_focus", &self.initial_focus)
            .field("return_focus", &self.return_focus)
            .field("flip", &self.flip)
            .field("shift", &self.shift)
            .field("collision_padding", &self.collision_padding)
            .field("auto_size", &self.auto_size)
            .field(
                "on_position_change",
                &self.on_position_change.as_ref().map(|_| "<callback>"),
            )
            .field("onclose", &self.onclose.as_ref().map(|_| "<callback>"))
            .finish()
    }
}

impl Default for Popover {
    fn default() -> Self {
        Self {
            opened: false,
            opened_fn: None,
            position: String::new(),
            offset: None,
            radius: String::new(),
            shadow: String::new(),
            with_arrow: false,
            arrow_size: None,
            arrow_offset: None,
            close_on_click_outside: true,
            outside_press_passthrough: true,
            close_on_escape: true,
            width: String::new(),
            z_index: None,
            trap_focus: false,
            initial_focus: String::new(),
            return_focus: true,
            flip: true,
            shift: true,
            collision_padding: None,
            auto_size: false,
            on_position_change: None,
            onclose: None,
        }
    }
}

impl Popover {
    /// The root's classes for the **closed** state.
    ///
    /// Split out from [`class_string`](Self::class_string), which adds
    /// `rinch-popover--opened` to it. The `opened_fn` effect used to rebuild the
    /// class list from this method on every toggle; since #717 it adds and
    /// removes `rinch-popover--opened` alone, so this is now only
    /// `class_string`'s closed half.
    pub fn class_string_closed(&self) -> String {
        let mut classes = vec!["rinch-popover"];

        if !self.position.is_empty() {
            if let Ok(pos) = self.position.parse::<PopoverPosition>() {
                classes.push(pos.class_name());
            }
        } else {
            classes.push(PopoverPosition::Bottom.class_name());
        }

        let radius_cls = crate::class_utils::radius_class("rinch-popover", &self.radius);
        classes.extend(radius_cls.as_deref());

        if !self.shadow.is_empty() {
            match self.shadow.as_str() {
                "xs" => classes.push("rinch-popover--shadow-xs"),
                "sm" => classes.push("rinch-popover--shadow-sm"),
                "md" => classes.push("rinch-popover--shadow-md"),
                "lg" => classes.push("rinch-popover--shadow-lg"),
                "xl" => classes.push("rinch-popover--shadow-xl"),
                _ => {}
            }
        }

        if self.with_arrow {
            classes.push("rinch-popover--with-arrow");
        }

        classes.join(" ")
    }

    /// The root's classes, including `rinch-popover--opened` when it is open.
    pub fn class_string(&self) -> String {
        let base = self.class_string_closed();
        if self.opened {
            format!("{base} rinch-popover--opened")
        } else {
            base
        }
    }
}

impl Component for Popover {
    fn render(&self, __scope: &mut RenderScope, children: &[NodeHandle]) -> NodeHandle {
        let mut style_parts = Vec::new();
        if let Some(offset) = self.offset {
            style_parts.push(format!("--rinch-popover-offset: {}px", offset));
        }
        if !self.width.is_empty() {
            style_parts.push(format!("--rinch-popover-width: {}", self.width));
        }
        if let Some(size) = self.arrow_size {
            style_parts.push(format!("--rinch-popover-arrow-size: {}px", size));
        }
        if let Some(offset) = self.arrow_offset {
            style_parts.push(format!("--rinch-popover-arrow-offset: {}px", offset));
        }
        // z_index (#474): the dropdown is a separate component, so the level
        // travels to it the way this component's width and offsets already do —
        // as an inherited custom property the stylesheet reads.
        if let Some(z) = self.z_index {
            style_parts.push(format!("--rinch-popover-z-index: {}", z));
        }

        let root = rinch_macros::rsx! { div { class: "rinch-popover" } };
        root.set_attribute("class", &self.class_string());
        if !style_parts.is_empty() {
            root.set_attribute("style", &style_parts.join("; "));
        }

        // The initial open state, from `opened_fn` when there is one — the same
        // precedence `Modal`, `Drawer` and `Notification` use.
        let is_opened = match &self.opened_fn {
            Some(f) => f(),
            None => self.opened,
        };

        // opened_fn (#474): keep the `--opened` class in step with the signal,
        // surgically, without re-rendering the component.
        //
        // Adding and removing the one class, never rewriting the attribute
        // (issue #717): a rewrite from a string captured during `render` drops
        // the universal `class:` prop, which the rsx macro merges onto the
        // returned handle *after* `render` returns (issue #647).
        if let Some(opened_fn) = self.opened_fn.clone() {
            let root_c = root.clone();
            __scope.create_effect(rinch_core::leftovers::runs_again(move || {
                if opened_fn() {
                    root_c.add_class(OPENED_CLASS);
                } else {
                    root_c.remove_class(OPENED_CLASS);
                }
            }));
        }

        for child in children {
            root.append_child(child);
        }

        // Keep the dropdown inside the viewport on each open (#1764): flipped
        // to the side it fits on, shifted along the other axis, capped and
        // scrolling when a top or bottom one fits on neither side. After the
        // children are in and the class effect above, so it finds and
        // measures a shown dropdown. An unknown `position` has no rule to
        // place against and is left alone.
        let pos = if self.position.is_empty() {
            Some(PopoverPosition::Bottom)
        } else {
            self.position.parse::<PopoverPosition>().ok()
        };
        if let Some(pos) = pos {
            let (side, align) = floating_side(pos);
            let opened = is_opened_fn(self);
            crate::floating::arm(
                crate::floating::Floating {
                    root: root.clone(),
                    root_class: "rinch-popover",
                    dropdown_class: "rinch-popover__dropdown",
                    side,
                    align,
                    offset: self.offset.unwrap_or(DEFAULT_OFFSET) as f32,
                    collision: crate::floating::Collision {
                        flip: self.flip,
                        shift: self.shift,
                        padding: self
                            .collision_padding
                            .unwrap_or(crate::floating::Collision::default().padding),
                        auto_size: self.auto_size,
                    },
                    class_for: Rc::new(move |s| {
                        if s == side {
                            pos.class_name()
                        } else {
                            flip(pos).class_name()
                        }
                    }),
                    on_side: self.on_position_change.clone().map(|cb| {
                        Rc::new(move |s| {
                            let used = if s == side { pos } else { flip(pos) };
                            cb.invoke(used.name().to_string());
                        }) as Rc<dyn Fn(crate::floating::Side)>
                    }),
                },
                opened,
            );
        }

        // close_on_click_outside (#474, #2168): light dismiss by default — a
        // press outside the root closes the popover and goes on to its
        // target. With `outside_press_passthrough: false`, the backdrop below.
        if self.close_on_click_outside && self.onclose.is_some() {
            if self.outside_press_passthrough {
                arm_light_dismiss(
                    __scope,
                    &root,
                    is_opened_fn(self),
                    self.onclose.clone().unwrap(),
                );
            } else {
                root.append_child(&self.backdrop(__scope, is_opened));
            }
        }

        // close_on_escape (#474). See `overlay_dismiss` for why the open check
        // is at dispatch time and not here.
        crate::overlay_dismiss::arm_close_on_escape(
            __scope,
            &root,
            self.close_on_escape,
            self.opened,
            self.opened_fn.as_ref(),
            self.onclose.as_ref(),
        );

        // trap_focus (#474). Off by default here, unlike `Modal`/`Drawer`: a
        // popover is not modal, and its root holds its **target** as well as
        // its dropdown — so a trap on it confines Tab to the trigger plus the
        // dropdown's own controls, which is what an opt-in menu-style popover
        // wants and what a tooltip-style one must not have.
        crate::overlay_focus::arm_trap_focus(
            __scope,
            &root,
            self.trap_focus,
            self.opened,
            self.opened_fn.as_ref(),
        );

        // Overlay focus (#695, #2168): the move in and the restore, each on
        // its own prop and not tied to `trap_focus`, as a browser's popover
        // focuses an `autofocus` descendant on show and returns the focus on
        // hide without a trap. In through the dropdown — the root holds the
        // target too, which "first" must not land on — and back when the
        // focus is anywhere in the root. Looked up once, here: a dropdown
        // that is not a direct child at render time (behind a reactive `if`)
        // is not found, and the move goes into the whole root instead.
        let into =
            crate::floating::find_dropdown(&root, "rinch-popover", "rinch-popover__dropdown")
                .unwrap_or_else(|| root.clone());
        crate::overlay_focus::arm_focus_move(
            __scope,
            &root,
            &into,
            self.initial_focus_policy(),
            self.return_focus || self.trap_focus,
            self.opened,
            self.opened_fn.as_ref(),
        );

        root
    }
}

impl Popover {
    /// Where the keyboard goes on open: `initial_focus` read as a policy,
    /// `None` for `"none"`. An unknown value reads as the default.
    fn initial_focus_policy(&self) -> Option<rinch_core::dom::FocusIntoPolicy> {
        use rinch_core::dom::FocusIntoPolicy as P;
        match self.initial_focus.trim().to_ascii_lowercase().as_str() {
            "none" => None,
            "first" => Some(P::FirstFocusable),
            _ => Some(P::AutofocusOnly),
        }
    }

    /// The invisible full-window backdrop of `outside_press_passthrough:
    /// false`: one z-level under the dropdown, so a press inside the popover
    /// still reaches its own content, and `fixed`, so "outside" does not stop
    /// at an `overflow` ancestor (copied from `DropdownMenu`, whose stylesheet
    /// note explains why). It takes the press: what was under it never sees
    /// it.
    fn backdrop(&self, __scope: &mut RenderScope, is_opened: bool) -> NodeHandle {
        let backdrop = rinch_macros::rsx! { div { class: "rinch-popover__backdrop" } };
        let display = |open: bool| {
            if open {
                "display: block"
            } else {
                "display: none"
            }
        };
        backdrop.set_attribute("style", display(is_opened));
        if let Some(opened_fn) = self.opened_fn.clone() {
            let backdrop_c = backdrop.clone();
            Effect::new(rinch_core::leftovers::runs_again(move || {
                backdrop_c.set_attribute("style", display(opened_fn()))
            }));
        }
        let cb = self.onclose.clone().unwrap();
        let handler_id = __scope.register_handler(move || cb.invoke());
        backdrop.set_attribute("data-rid", &handler_id.0.to_string());
        // A press of any button outside dismisses, not only a left one (#1093).
        backdrop.set_attribute(rinch_core::events::BACKDROP_ATTRIBUTE, "");
        backdrop
    }
}

/// The popover's open state as a getter: `opened_fn`, else the static prop.
fn is_opened_fn(p: &Popover) -> ReactiveBool {
    match &p.opened_fn {
        Some(f) => f.clone(),
        None => {
            let opened = p.opened;
            Rc::new(move || opened)
        }
    }
}

/// Close on a press outside `root`, of any button, letting the press through
/// (`rinch_core::events::push_outside_press_handler`, #2168). Checked at the
/// press, not here: a closed popover stays mounted. A press on the target is
/// inside, so a toggling trigger is left to toggle; a press on an overlay
/// written inside the dropdown (a `Select`'s list or backdrop, a nested
/// popover) is inside too, and closes only that one.
fn arm_light_dismiss(
    __scope: &mut RenderScope,
    root: &NodeHandle,
    opened: ReactiveBool,
    onclose: rinch_core::Callback,
) {
    let handle = rinch_core::events::push_outside_press_handler(root, move || {
        let open = opened();
        if open {
            onclose.invoke();
        }
        open
    });
    __scope.on_cleanup(move || drop(handle));
}

/// The dropdown's gap from its target when `offset` is not set: the fallback
/// of `--rinch-popover-offset` in `styles/popover.rs`.
const DEFAULT_OFFSET: i32 = 8;

/// The side and alignment a position places the dropdown at.
fn floating_side(pos: PopoverPosition) -> (crate::floating::Side, crate::floating::Align) {
    use crate::floating::{Align, Side};
    use PopoverPosition as P;
    match pos {
        P::Top => (Side::Top, Align::Center),
        P::TopStart => (Side::Top, Align::Start),
        P::TopEnd => (Side::Top, Align::End),
        P::Bottom => (Side::Bottom, Align::Center),
        P::BottomStart => (Side::Bottom, Align::Start),
        P::BottomEnd => (Side::Bottom, Align::End),
        P::Left => (Side::Left, Align::Center),
        P::LeftStart => (Side::Left, Align::Start),
        P::LeftEnd => (Side::Left, Align::End),
        P::Right => (Side::Right, Align::Center),
        P::RightStart => (Side::Right, Align::Start),
        P::RightEnd => (Side::Right, Align::End),
    }
}

/// The same alignment on the opposite side.
fn flip(pos: PopoverPosition) -> PopoverPosition {
    use PopoverPosition as P;
    match pos {
        P::Top => P::Bottom,
        P::TopStart => P::BottomStart,
        P::TopEnd => P::BottomEnd,
        P::Bottom => P::Top,
        P::BottomStart => P::TopStart,
        P::BottomEnd => P::TopEnd,
        P::Left => P::Right,
        P::LeftStart => P::RightStart,
        P::LeftEnd => P::RightEnd,
        P::Right => P::Left,
        P::RightStart => P::LeftStart,
        P::RightEnd => P::LeftEnd,
    }
}

/// Target element that the popover is anchored to.
#[derive(Debug, Default)]
pub struct PopoverTarget;

impl Component for PopoverTarget {
    fn render(&self, __scope: &mut RenderScope, children: &[NodeHandle]) -> NodeHandle {
        let target = rinch_macros::rsx! { div { class: "rinch-popover__target" } };
        for child in children {
            target.append_child(child);
        }
        target
    }
}

/// Dropdown content of the popover.
#[derive(Debug, Default)]
pub struct PopoverDropdown;

impl Component for PopoverDropdown {
    fn render(&self, __scope: &mut RenderScope, children: &[NodeHandle]) -> NodeHandle {
        let dropdown = rinch_macros::rsx! { div { class: "rinch-popover__dropdown" } };
        for child in children {
            dropdown.append_child(child);
        }
        dropdown
    }
}
