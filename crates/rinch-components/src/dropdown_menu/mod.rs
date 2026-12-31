//! DropdownMenu component.
//!
//! A dropdown menu component (distinct from native AppMenu/Menu).

use rinch_core::Callback;
use rinch_core::Component;
use rinch_core::Signal;
use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::reactive::Effect;
use std::rc::Rc;

/// The one class the `opened_fn` effect owns.
///
/// `styles/dropdown_menu.rs` keeps `.rinch-dropdown-menu__dropdown` and
/// `.rinch-dropdown-menu__backdrop` at `display: none` and shows both from
/// `.rinch-dropdown-menu--opened`, so the class *is* the show/hide. It used to
/// be emitted by [`DropdownMenu::class_string`] and matched by nothing at all,
/// while the reveal was an inline `style` rewrite on each panel — issue #760.
const OPENED_CLASS: &str = "rinch-dropdown-menu--opened";

mod close_registry;
#[cfg(test)]
mod close_signal_tests;
mod parts;

#[cfg(test)]
pub(crate) use close_registry::registered_menu_count;
pub(crate) use close_registry::{
    MENU_CLOSE_ID_ATTR, close_menu_signal, find_menu_close_signal, register_menu_close_signal,
    unregister_menu_close_signal,
};
pub use parts::{
    DropdownMenuDivider, DropdownMenuDropdown, DropdownMenuItem, DropdownMenuLabel,
    DropdownMenuTarget,
};

/// Reactive callback type for opened state.
pub type ReactiveBool = Rc<dyn Fn() -> bool>;

/// Dropdown menu position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DropdownMenuPosition {
    #[default]
    Bottom,
    BottomStart,
    BottomEnd,
    Top,
    TopStart,
    TopEnd,
    Left,
    LeftStart,
    LeftEnd,
    Right,
    RightStart,
    RightEnd,
}

impl DropdownMenuPosition {
    pub fn class_name(&self) -> &'static str {
        match self {
            DropdownMenuPosition::Bottom => "rinch-dropdown-menu--bottom",
            DropdownMenuPosition::BottomStart => "rinch-dropdown-menu--bottom-start",
            DropdownMenuPosition::BottomEnd => "rinch-dropdown-menu--bottom-end",
            DropdownMenuPosition::Top => "rinch-dropdown-menu--top",
            DropdownMenuPosition::TopStart => "rinch-dropdown-menu--top-start",
            DropdownMenuPosition::TopEnd => "rinch-dropdown-menu--top-end",
            DropdownMenuPosition::Left => "rinch-dropdown-menu--left",
            DropdownMenuPosition::LeftStart => "rinch-dropdown-menu--left-start",
            DropdownMenuPosition::LeftEnd => "rinch-dropdown-menu--left-end",
            DropdownMenuPosition::Right => "rinch-dropdown-menu--right",
            DropdownMenuPosition::RightStart => "rinch-dropdown-menu--right-start",
            DropdownMenuPosition::RightEnd => "rinch-dropdown-menu--right-end",
        }
    }
}

impl std::str::FromStr for DropdownMenuPosition {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().replace('-', "_").as_str() {
            "bottom" => Ok(DropdownMenuPosition::Bottom),
            "bottom_start" | "bottomstart" => Ok(DropdownMenuPosition::BottomStart),
            "bottom_end" | "bottomend" => Ok(DropdownMenuPosition::BottomEnd),
            "top" => Ok(DropdownMenuPosition::Top),
            "top_start" | "topstart" => Ok(DropdownMenuPosition::TopStart),
            "top_end" | "topend" => Ok(DropdownMenuPosition::TopEnd),
            "left" => Ok(DropdownMenuPosition::Left),
            "left_start" | "leftstart" => Ok(DropdownMenuPosition::LeftStart),
            "left_end" | "leftend" => Ok(DropdownMenuPosition::LeftEnd),
            "right" => Ok(DropdownMenuPosition::Right),
            "right_start" | "rightstart" => Ok(DropdownMenuPosition::RightStart),
            "right_end" | "rightend" => Ok(DropdownMenuPosition::RightEnd),
            _ => Err(()),
        }
    }
}

/// A dropdown menu component.
///
/// # Example
///
/// ```ignore
/// let show_menu = Signal::new(false);
///
/// rsx! {
///     DropdownMenu {
///         opened_fn: move || show_menu.get(),
///         on_close: move || show_menu.set(false),
///         DropdownMenuTarget {
///             Button { onclick: move || show_menu.update(|v| *v = !*v),
///                 "Options"
///             }
///         }
///         DropdownMenuDropdown {
///             DropdownMenuItem { onclick: || println!("Edit"), "Edit" }
///             DropdownMenuItem { onclick: || println!("Delete"), "Delete" }
///             DropdownMenuDivider {}
///             DropdownMenuItem { color: "red", "Delete All" }
///         }
///     }
/// }
/// ```
pub struct DropdownMenu {
    /// Whether the menu is open (static, for initial render or non-reactive use).
    pub opened: bool,
    /// Reactive opened getter - use this for fine-grained updates.
    pub opened_fn: Option<ReactiveBool>,
    /// Position relative to target.
    pub position: String,
    /// Offset from target.
    pub offset: Option<i32>,
    /// Border radius.
    pub radius: String,
    /// Shadow size.
    pub shadow: String,
    /// Whether clicking outside closes menu. Requires `on_close` to actually
    /// close — the menu's open state is owned by the caller via `opened_fn`,
    /// and the backdrop fires `on_close` so the caller can flip their signal.
    ///
    /// The backdrop is a `position: fixed` box covering the viewport (see the
    /// note on `.rinch-dropdown-menu__backdrop` in `styles::dropdown_menu`), so
    /// "outside" means the whole window — including the app's own fixed chrome
    /// — and not merely the panel's clipping ancestor. It was `absolute` and
    /// clipped to that ancestor between PR #317 and #324's stage C.
    pub close_on_click_outside: bool,
    /// Whether clicking an item closes the menu. Requires `on_close`; when
    /// true, item clicks fire `on_close` automatically so the caller doesn't
    /// need `set(false)` boilerplate inside every item's onclick.
    pub close_on_item_click: bool,
    /// Fired when the user clicks outside the menu or clicks a menu item
    /// (gated by `close_on_click_outside` and `close_on_item_click` flags).
    /// The caller should set their `opened_fn` source to false from here.
    pub on_close: Option<Callback>,
    /// Width of the dropdown.
    pub width: String,
    /// Z-index.
    pub z_index: Option<i32>,
    /// Escape closes the menu (through `on_close`) and returns the focus to
    /// the element that held it when the menu opened (#2169). An open
    /// `DropdownMenuSub` takes Escape first and closes only itself.
    pub close_on_escape: bool,
    /// The menu closes (through `on_close`) when the focus leaves it — its
    /// target and its panel — or the window loses the keyboard (#799): Tab
    /// past the last item closes it and moves on, as a WAI-ARIA menu button's
    /// menu does, and Chrome's menus close on deactivation.
    pub close_on_focus_leave: bool,
    /// ArrowUp/ArrowDown/Home/End and type-ahead move the focus among the
    /// items while the menu is open (#2169) — see `menu_nav`'s module docs.
    pub keyboard_nav: bool,
    /// ArrowDown on the last item goes to the first, and ArrowUp on the
    /// first to the last (Chrome's menus: `arrow_key_selection_wraps`).
    pub loop_focus: bool,
    /// A letter or digit moves to the next item whose label starts with it;
    /// a single match is activated (Chrome's `SelectByChar`).
    pub typeahead: bool,
    /// Escape hatch: offered each key press the open menu would answer,
    /// before it; `true` consumes the key. Escape included: with
    /// `close_on_escape`, the menu closes only when the hook declines it
    /// (#3442). See [`MenuKeyHook`](crate::MenuKeyHook) for the keys it is
    /// not offered.
    pub on_key: Option<crate::menu_nav::MenuKeyHook>,
    /// Internal signal `DropdownMenuItem` children close by setting it to
    /// `false` (issue #714: resolved at click time from the DOM, not at
    /// render time from a thread-local — see `register_menu_close_signal`).
    /// `DropdownMenu` observes the transition to fire `on_close`. Set
    /// automatically — not a user prop.
    #[doc(hidden)]
    pub _close_signal: Signal<bool>,
    /// This menu's entry in `MENU_CLOSE_REGISTRY`, stamped on `root` via
    /// `MENU_CLOSE_ID_ATTR` so a late-rendered item can still find it. Set
    /// automatically — not a user prop.
    #[doc(hidden)]
    pub _close_signal_id: u64,
}

impl std::fmt::Debug for DropdownMenu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DropdownMenu")
            .field("opened", &self.opened)
            .field("opened_fn", &self.opened_fn.as_ref().map(|_| "<reactive>"))
            .field("position", &self.position)
            .finish()
    }
}

impl Default for DropdownMenu {
    fn default() -> Self {
        // Initialized to true; items publish a close request by setting it to
        // false. The registry id is minted here rather than in `render` only
        // because this is where `close_sig` is minted — `render` stamps it on
        // `root` once that exists (issue #714, same pattern as `ContextMenu`).
        let close_sig = Signal::new(true);
        let close_signal_id = register_menu_close_signal(close_sig);
        Self {
            opened: false,
            opened_fn: None,
            position: String::new(),
            offset: None,
            radius: String::new(),
            shadow: String::new(),
            close_on_click_outside: true,
            close_on_item_click: true,
            on_close: None,
            width: String::new(),
            z_index: None,
            close_on_escape: true,
            close_on_focus_leave: true,
            keyboard_nav: true,
            loop_focus: true,
            typeahead: true,
            on_key: None,
            _close_signal: close_sig,
            _close_signal_id: close_signal_id,
        }
    }
}

impl DropdownMenu {
    /// Resolved user position (or default `Bottom`).
    fn resolved_position(&self) -> DropdownMenuPosition {
        if self.position.is_empty() {
            DropdownMenuPosition::Bottom
        } else {
            self.position
                .parse::<DropdownMenuPosition>()
                .unwrap_or(DropdownMenuPosition::Bottom)
        }
    }

    pub fn class_string(&self) -> String {
        let mut classes = vec!["rinch-dropdown-menu"];

        classes.push(self.resolved_position().class_name());

        let radius_cls = crate::class_utils::radius_class("rinch-dropdown-menu", &self.radius);
        classes.extend(radius_cls.as_deref());

        if !self.shadow.is_empty() {
            match self.shadow.as_str() {
                "xs" => classes.push("rinch-dropdown-menu--shadow-xs"),
                "sm" => classes.push("rinch-dropdown-menu--shadow-sm"),
                "md" => classes.push("rinch-dropdown-menu--shadow-md"),
                "lg" => classes.push("rinch-dropdown-menu--shadow-lg"),
                "xl" => classes.push("rinch-dropdown-menu--shadow-xl"),
                _ => {}
            }
        }

        if self.opened {
            classes.push(OPENED_CLASS);
        }

        classes.join(" ")
    }
}

impl Component for DropdownMenu {
    fn render(&self, __scope: &mut RenderScope, children: &[NodeHandle]) -> NodeHandle {
        let mut style_parts = Vec::new();
        if let Some(offset) = self.offset {
            style_parts.push(format!("--rinch-dropdown-menu-offset: {}px", offset));
        }
        if !self.width.is_empty() {
            style_parts.push(format!("--rinch-dropdown-menu-width: {}", self.width));
        }
        // z_index (#474): an inherited custom property, because the dropdown is a
        // separate component and because the backdrop's level is derived from
        // the panel's in CSS — one number moves both and keeps the backdrop
        // below the items.
        //
        // It had a third reason until #760: the panel's and the backdrop's
        // inline `style` were rewritten wholesale by the visibility effects, so
        // an inline `z-index` on either would have been dropped the first time
        // the menu opened. Those effects are gone — the reveal is a class on the
        // root now — so that hazard is gone with them, and the custom property
        // stays for the two reasons above.
        if let Some(z) = self.z_index {
            style_parts.push(format!("--rinch-dropdown-menu-z-index: {}", z));
        }

        let root = rinch_macros::rsx! { div { class: "rinch-dropdown-menu" } };
        root.set_attribute("class", &self.class_string());

        if !style_parts.is_empty() {
            root.set_attribute("style", &style_parts.join("; "));
        }

        // Stamped for this menu's whole lifetime (issue #714) — see
        // `register_menu_close_signal`'s doc comment — so a `DropdownMenuItem`
        // that renders late, inside a reactive block nested in `children`,
        // still finds its menu by walking up from the button actually
        // clicked rather than from whatever rendered when the item did.
        root.set_attribute(MENU_CLOSE_ID_ATTR, &self._close_signal_id.to_string());
        {
            let close_signal_id = self._close_signal_id;
            rinch_core::reactive::on_cleanup(move || {
                unregister_menu_close_signal(close_signal_id);
            });
        }

        for child in children {
            root.append_child(child);
        }

        // If reactive opened_fn is provided, create an Effect to toggle the
        // `--opened` class and reposition near the viewport edge.
        //
        // The class, not an inline `display` write per panel (issue #760):
        // `styles/dropdown_menu.rs` hides `.rinch-dropdown-menu__dropdown` and
        // `.rinch-dropdown-menu__backdrop` and shows both under
        // `.rinch-dropdown-menu--opened`. What it costs is that "the dropdown"
        // is now named by its class rather than by its position among the
        // children — a caller who passes some *other* element as a second child
        // gets an element that is always visible, where the positional write
        // hid it. That is the documented composition (`DropdownMenuTarget` +
        // `DropdownMenuDropdown`).
        //
        // The panel does not have to be a direct child of this root: `rsx!`
        // often wraps it (an `{Option}`, an `else if` branch, a helper whose
        // body is an `if`), and the sheet's panel rule reaches through any
        // wrapper while still keeping a closed menu nested in this one's panel
        // closed. Its one limit, and why it is spelled the way it is, are in
        // the note above that rule. (This is no longer the shape `Popover` has:
        // its rule is still a plain descendant one, wrapper-tolerant but opening
        // nested popovers too — issue #778.)
        //
        // The effect adds and removes the one class rather than rewriting
        // `class` (issue #717): the rsx `class:` prop is merged onto the
        // returned handle *after* `render` returns.
        if let Some(ref opened_fn) = self.opened_fn {
            let opened_fn_vis = opened_fn.clone();
            let root_vis = root.clone();
            Effect::new(rinch_core::leftovers::runs_again(move || {
                if opened_fn_vis() {
                    root_vis.add_class(OPENED_CLASS);
                } else {
                    root_vis.remove_class(OPENED_CLASS);
                    // A closing menu closes every submenu open in it (#2214).
                    crate::dropdown_menu_sub::close_subs_within(&root_vis);
                }
            }));
        }

        // Keep the panel inside the viewport on each open (#1764): flipped to
        // the side it fits on, shifted back from the left and right edges,
        // capped and scrolling when it fits on neither side. It replaced a
        // flip decided from the opening click before the panel was measured (a
        // 220px guess), which never shifted. Only the top and bottom positions
        // have rules to place against; the left and right ones are left alone.
        // After the class effect above, so it measures a shown panel.
        let user_pos = self.resolved_position();
        if let Some((side, align)) = floating_side(user_pos) {
            let opened: Rc<dyn Fn() -> bool> = match &self.opened_fn {
                Some(f) => f.clone(),
                None => {
                    let opened = self.opened;
                    Rc::new(move || opened)
                }
            };
            crate::floating::arm(
                crate::floating::Floating {
                    root: root.clone(),
                    root_class: "rinch-dropdown-menu",
                    dropdown_class: "rinch-dropdown-menu__dropdown",
                    side,
                    align,
                    offset: self.offset.unwrap_or(DEFAULT_OFFSET) as f32,
                    collision: crate::floating::Collision::default(),
                    class_for: Rc::new(move |s| {
                        if s == side {
                            user_pos.class_name()
                        } else {
                            flip_position(user_pos).class_name()
                        }
                    }),
                    on_side: None,
                },
                opened,
            );
        }

        // close_on_item_click: items publish close requests by setting
        // _close_signal to false (found via MENU_CLOSE_ID_ATTR on `root`,
        // stamped above). We observe true→false transitions and forward to
        // on_close. Don't
        // write back to close_sig inside this effect — that would borrow_mut
        // the running effect's own closure and panic. Instead, a separate
        // effect resets close_sig to true on the next opened_fn rising edge
        // (menu reopen), so the next item click is observable as a fresh
        // transition.
        if self.close_on_item_click && self.on_close.is_some() {
            let close_sig = self._close_signal;
            let cb = self.on_close.clone().unwrap();
            let last = std::rc::Rc::new(std::cell::Cell::new(true));
            let last_e = last.clone();
            let root_close = root.clone();
            Effect::new(rinch_core::leftovers::runs_again(move || {
                let is_true = close_sig.get();
                if last_e.get() && !is_true {
                    crate::dropdown_menu_sub::close_subs_within(&root_close);
                    cb.invoke();
                }
                last_e.set(is_true);
            }));

            // Reset close_sig to true on opened_fn rising edge so the next
            // item click registers as a transition. Separate effect = no
            // re-entrancy with the transition watcher above.
            if let Some(ref opened_fn) = self.opened_fn {
                let f = opened_fn.clone();
                let last_open = std::rc::Rc::new(std::cell::Cell::new(false));
                Effect::new(rinch_core::leftovers::runs_again(move || {
                    let open = f();
                    if open && !last_open.get() {
                        close_sig.set(true);
                    }
                    last_open.set(open);
                }));
            }
        }

        // Keys and Escape while open (#2169): `menu_nav::arm_menu_keys`.
        {
            let is_open: Rc<dyn Fn() -> bool> = match &self.opened_fn {
                Some(f) => f.clone(),
                None => {
                    let opened = self.opened;
                    Rc::new(move || opened)
                }
            };
            let root_for_panel = root.clone();
            let on_escape: Option<Rc<dyn Fn()>> = self.on_close.clone().map(|cb| {
                let root = root.clone();
                Rc::new(move || {
                    crate::dropdown_menu_sub::close_subs_within(&root);
                    cb.invoke();
                }) as Rc<dyn Fn()>
            });
            crate::menu_nav::arm_menu_keys(
                __scope,
                root.clone(),
                Rc::new(move || {
                    crate::floating::find_dropdown(
                        &root_for_panel,
                        "rinch-dropdown-menu",
                        "rinch-dropdown-menu__dropdown",
                    )
                }),
                is_open,
                crate::menu_nav::MenuKeyOptions {
                    close_on_escape: self.close_on_escape,
                    keyboard_nav: self.keyboard_nav,
                    loop_focus: self.loop_focus,
                    typeahead: self.typeahead,
                    on_key: self.on_key.clone(),
                    close_on_focus_leave: self.close_on_focus_leave,
                },
                on_escape,
            );
        }

        // close_on_click_outside: render an invisible backdrop that fires
        // on_close when clicked. Sibling of the dropdown content inside the
        // position:relative root, `position: fixed` so it covers the window
        // whatever clips that root, and a z-index below the panel's so option
        // clicks still hit the items. Mirrors the Select pattern.
        //
        // Fixed rather than absolute is load-bearing, not incidental — the
        // long note above `.rinch-dropdown-menu__backdrop` says why.
        if self.close_on_click_outside && self.on_close.is_some() {
            let backdrop = rinch_macros::rsx! { div { class: "rinch-dropdown-menu__backdrop" } };
            // No inline `display` here and no effect of its own: the sheet's
            // `.rinch-dropdown-menu--opened > .rinch-dropdown-menu__backdrop`
            // rule shows it from the root's class, which the effect above keeps
            // in step with `opened_fn` (issue #760).

            let cb = self.on_close.clone().unwrap();
            let handler_id = __scope.register_handler(move || cb.invoke());
            backdrop.set_attribute("data-rid", &handler_id.0.to_string());
            // A press of any button outside dismisses, not only a left one (#1093).
            backdrop.set_attribute(rinch_core::events::BACKDROP_ATTRIBUTE, "");

            root.append_child(&backdrop);
        }

        root
    }
}

/// The panel's gap from its trigger when `offset` is not set: the fallback of
/// `--rinch-dropdown-menu-offset` in `styles/dropdown_menu.rs`.
const DEFAULT_OFFSET: i32 = 4;

/// The side and alignment a position places the panel at, for the ones the
/// stylesheet has rules for. `Bottom` and `Top` are start-aligned there.
fn floating_side(
    pos: DropdownMenuPosition,
) -> Option<(crate::floating::Side, crate::floating::Align)> {
    use crate::floating::{Align, Side};
    use DropdownMenuPosition as P;
    Some(match pos {
        P::Bottom | P::BottomStart => (Side::Bottom, Align::Start),
        P::BottomEnd => (Side::Bottom, Align::End),
        P::Top | P::TopStart => (Side::Top, Align::Start),
        P::TopEnd => (Side::Top, Align::End),
        _ => return None,
    })
}

/// Flip a position from Bottom* ↔ Top* (other positions return unchanged).
fn flip_position(pos: DropdownMenuPosition) -> DropdownMenuPosition {
    match pos {
        DropdownMenuPosition::Bottom => DropdownMenuPosition::Top,
        DropdownMenuPosition::BottomStart => DropdownMenuPosition::TopStart,
        DropdownMenuPosition::BottomEnd => DropdownMenuPosition::TopEnd,
        DropdownMenuPosition::Top => DropdownMenuPosition::Bottom,
        DropdownMenuPosition::TopStart => DropdownMenuPosition::BottomStart,
        DropdownMenuPosition::TopEnd => DropdownMenuPosition::BottomEnd,
        other => other,
    }
}
