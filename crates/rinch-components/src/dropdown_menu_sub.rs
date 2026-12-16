//! `DropdownMenuSub`: a cascading submenu row in a `DropdownMenu`,
//! a `ContextMenu` or another submenu (issue #2214).
//!
//! # Defaults, and where they come from
//!
//! Chrome's own menus (`ui/views/controls/menu/`), which its context menu
//! uses on Windows and Linux:
//!
//! - **Open delay 400 ms** — `MenuConfig::show_delay = 400`, the delay
//!   "between when menus are selected or moused over and the menu appears".
//! - **Close delay 400 ms** — Chrome has no separate close delay: hovering a
//!   sibling row starts the same show timer, and when it fires
//!   `MenuController::CommitPendingSelection` closes the open submenu.
//! - **The pointer leaving every menu keeps the submenu open**
//!   (`HandleMouseLocation`: views "keeps the submenu open" for imprecise
//!   movement). Only a move onto another row of the same panel closes it.
//! - **No safe triangle** — Chrome's diagonal tolerance is the 400 ms timer.
//!   [`DropdownMenuSub::safe_triangle`] turns one on.
//! - **3 px overlap** with the parent panel — `submenu_horizontal_overlap =
//!   3`, the default of `--rinch-dropdown-menu-sub-offset` (`-3px`). The
//!   flyout's first row lines up with the row that opened it.
//! - **Flip** to the panel's other side when it would cross the window's
//!   right edge, and **shift** back inside vertically (`CalculateMenuBounds`),
//!   kept [`EDGE_MARGIN`] from the edge as `ContextMenu` keeps its menu.
//! - **Keys** (`OnKeyPressed`): ArrowRight, Enter or Space opens and focuses
//!   the first row; ArrowLeft and Escape close only the innermost submenu and
//!   return the focus to its row.
//! - **A press opens at once** (`OnMousePressed`: "commit the selection
//!   immediately").
//!
//! # How it is built
//!
//! The flyout stays in the DOM under its row, so the CSS cascade reaches it
//! from the menu, any ancestor or the submenu itself, and an item inside it
//! closes the whole menu by the same DOM walk as any other item (a submenu
//! carries no menu-close id of its own). It is `position: fixed` and placed in
//! viewport pixels from the measured row and panel, which takes it out of the
//! parent panel's overflow clip (a capped `DropdownMenu` panel, `ContextMenu`'s
//! scrolling frame) on desktop and in the browser alike. Its origin is
//! measured with `left`/`top` at 0, so a transformed ancestor (which a
//! browser makes the containing block of a fixed box) is accounted for. The
//! offset is a CSS custom property, read through a probe box.
//!
//! **Pointer.** The row's `data-onenter` arms the open timer and gives the
//! parent panel one `data-onmousemove` (only panels holding a submenu get
//! one). That handler tracks the pointer geometrically: off the row, a
//! pending open is cancelled; onto another row of the panel, the open submenu
//! is scheduled to close. When the close timer fires it checks the last
//! pointer position against the submenu's region (row, flyout and its open
//! descendants') once more.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use rinch_core::Component;
use rinch_core::Signal;
use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::events::{EventHandlerId, KeyEventKind};
use rinch_core::reactive::{Effect, ElementBounds};
use rinch_core::{DismissHandle, TimeoutHandle, clear_timeout, set_timeout};
use rinch_tabler_icons::{TablerIcon, TablerIconStyle, render_tabler_icon};

use crate::menu_nav::{contains, has_class, nearest_panel, panel_items};
mod interaction;
mod placement;
#[cfg(test)]
mod tests;

use interaction::*;
pub(crate) use interaction::{close_subs_within, open_from_trigger};
use placement::*;

/// Chromium `MenuConfig::show_delay`.
pub const DEFAULT_SUB_OPEN_DELAY_MS: u32 = 400;
/// Chromium's sibling switch happens on the same show timer.
pub const DEFAULT_SUB_CLOSE_DELAY_MS: u32 = 400;
/// Space kept between a shifted flyout and the window's edge (`ContextMenu`'s).
pub const EDGE_MARGIN: f32 = 4.0;

const SUB_CLASS: &str = "rinch-dropdown-menu__sub";
const OPENED_CLASS: &str = "rinch-dropdown-menu__sub--opened";
const LEFT_CLASS: &str = "rinch-dropdown-menu__sub--left";
const SUB_ID_ATTR: &str = "data-rinch-menu-sub-id";
/// Marks a panel `data-onmousemove` this module installed.
const PANEL_MARK: &str = "data-rinch-menu-pointer";

/// A cascading submenu row.
///
/// ```ignore
/// DropdownMenuDropdown {
///     DropdownMenuItem { onclick: || open(), "Open" }
///     DropdownMenuSub { label: "New", left_section: TablerIcon::Plus,
///         DropdownMenuItem { onclick: || new_file(), "File" }
///         DropdownMenuSub { label: "From template",
///             DropdownMenuItem { onclick: || from("a"), "Report" }
///         }
///     }
/// }
/// ```
///
/// The children are the flyout's content — `DropdownMenuItem`,
/// `DropdownMenuLabel`, `DropdownMenuDivider` or another `DropdownMenuSub`.
/// It works the same inside `DropdownMenuDropdown`, `ContextMenuDropdown` and
/// another submenu. Choosing an item anywhere in the tree closes the whole
/// menu; a disabled submenu never opens.
#[derive(Debug)]
pub struct DropdownMenuSub {
    /// The row's text.
    pub label: String,
    /// Left section icon (as `DropdownMenuItem`'s).
    pub left_section: Option<TablerIcon>,
    /// Text color (as `DropdownMenuItem`'s).
    pub color: String,
    /// A disabled submenu does not open, by pointer or key.
    pub disabled: bool,
    /// The trailing icon; `None` is the default chevron (`ChevronRight`).
    pub chevron: Option<TablerIcon>,
    /// No trailing icon at all.
    pub hide_chevron: bool,
    /// Hover time before the flyout opens, in ms (Chrome: 400).
    pub open_delay: u32,
    /// Time on another row of the panel before the flyout closes, in ms
    /// (Chrome: 400). With [`safe_triangle`](Self::safe_triangle) on, a short
    /// or zero delay is the usual pairing.
    pub close_delay: u32,
    /// Open on hover (after `open_delay`).
    pub open_on_hover: bool,
    /// Open at once when the row is pressed.
    pub open_on_click: bool,
    /// Keep the flyout open, and keep sibling rows from opening theirs, while
    /// the pointer moves inside the triangle from where it left the row to
    /// the flyout's near edge. Off by default: Chrome has none.
    pub safe_triangle: bool,
    /// Open on the panel's other side when it does not fit on its own.
    pub flip: bool,
    /// Move the flyout back inside the window when it runs past an edge (and
    /// cap its height, scrolling, when it is taller than the window).
    pub shift: bool,
    /// Horizontal gap between the parent panel and the flyout, in px
    /// (negative overlaps). Written as `--rinch-dropdown-menu-sub-offset` on
    /// the submenu; unset, the cascade's value applies (default `-3px`).
    pub offset: Option<i32>,
    /// A window resize while open closes the submenu (Chrome closes its
    /// menus when the window's bounds change). Off: it is placed again.
    pub close_on_resize: bool,
}

impl Default for DropdownMenuSub {
    fn default() -> Self {
        Self {
            label: String::new(),
            left_section: None,
            color: String::new(),
            disabled: false,
            chevron: None,
            hide_chevron: false,
            open_delay: DEFAULT_SUB_OPEN_DELAY_MS,
            close_delay: DEFAULT_SUB_CLOSE_DELAY_MS,
            open_on_hover: true,
            open_on_click: true,
            safe_triangle: false,
            flip: true,
            shift: true,
            offset: None,
            close_on_resize: true,
        }
    }
}

#[derive(Clone, Copy)]
struct Opts {
    disabled: bool,
    open_delay: u32,
    close_delay: u32,
    open_on_hover: bool,
    open_on_click: bool,
    safe_triangle: bool,
    flip: bool,
    shift: bool,
    close_on_resize: bool,
}

struct Sub {
    root: NodeHandle,
    trigger: NodeHandle,
    flyout: NodeHandle,
    probe: NodeHandle,
    /// A hidden `position: fixed` box the size of the viewport, shown while
    /// open: its bounds change when the window is resized.
    sentinel: NodeHandle,
    opened: Signal<bool>,
    is_open: Cell<bool>,
    opts: Opts,
    open_timer: Cell<Option<TimeoutHandle>>,
    close_timer: Cell<Option<TimeoutHandle>>,
    /// Whether the pointer is on the row, from its enter and leave. A
    /// pending open fires only while it is: a pointer that crossed the row
    /// into another flyout, or out of the menu, opens nothing (Chrome drops
    /// the pending selection).
    on_row: Cell<bool>,
    /// Where the pointer last was on the row (the safe triangle's apex).
    exit_point: Cell<Option<(f32, f32)>>,
    dismiss: RefCell<Option<DismissHandle>>,
    placement: RefCell<Placement>,
}

rinch_core::doc_keyed! {
    /// Every rendered submenu, as `(id, its document, sub)`. Swept with its
    /// document (#2797): a submenu rendered where no scope will unregister it
    /// goes when the document dies.
    static SUBS: rinch_core::DocList<(u64, u64, Rc<Sub>)> = rinch_core::DocList::new(|s| Some(s.1));
}

thread_local! {
    static NEXT_SUB: Cell<u64> = const { Cell::new(1) };
    /// The pointer's last position over a menu panel (viewport px).
    static LAST_POINTER: Cell<Option<(f32, f32)>> = const { Cell::new(None) };
}

/// How many submenus are registered on this thread, whatever their
/// document: what a test asserts stays flat as windows open and close
/// (#2797). Not part of the API.
#[doc(hidden)]
pub fn __registered_count() -> usize {
    SUBS.with(|s| s.len())
}

fn sub_for(node: &NodeHandle) -> Option<Rc<Sub>> {
    let id = node.get_attribute(SUB_ID_ATTR)?.parse::<u64>().ok()?;
    SUBS.with(|s| s.iter().find(|s| s.0 == id).map(|s| s.2.clone()))
}

fn all_subs() -> Vec<Rc<Sub>> {
    SUBS.with(|s| s.iter().map(|s| s.2.clone()).collect())
}

impl Component for DropdownMenuSub {
    fn render(&self, __scope: &mut RenderScope, children: &[NodeHandle]) -> NodeHandle {
        let root = rinch_macros::rsx! { div { class: "rinch-dropdown-menu__sub" } };
        root.set_attribute("class", SUB_CLASS);
        if let Some(offset) = self.offset {
            root.set_attribute(
                "style",
                &format!("--rinch-dropdown-menu-sub-offset: {offset}px"),
            );
        }

        // The row: a menu item, so it looks and navigates like one.
        let trigger = rinch_macros::rsx! { button { class: "rinch-dropdown-menu__item" } };
        let mut classes = vec![
            crate::menu_nav::ITEM_CLASS,
            "rinch-dropdown-menu__sub-trigger",
        ];
        trigger.set_attribute("role", "menuitem");
        if self.disabled {
            classes.push("rinch-dropdown-menu__item--disabled");
            trigger.set_attribute("disabled", "");
        }
        trigger.set_attribute("class", &classes.join(" "));
        trigger.set_attribute("aria-haspopup", "menu");
        trigger.set_attribute("aria-expanded", "false");
        if !self.color.is_empty() {
            let c = &self.color;
            let value = if c.starts_with('#') || c.starts_with("rgb") || c.starts_with("hsl") {
                c.clone()
            } else {
                format!("var(--rinch-color-{c}-6)")
            };
            trigger.set_attribute(
                "style",
                &format!("--rinch-dropdown-menu-item-color: {value}"),
            );
        }
        if let Some(icon) = self.left_section {
            let span = rinch_macros::rsx! { span { class: "rinch-dropdown-menu__item-left" } };
            span.append_child(&render_tabler_icon(__scope, icon, TablerIconStyle::Outline));
            trigger.append_child(&span);
        }
        let label = rinch_macros::rsx! { span { class: "rinch-dropdown-menu__item-label" } };
        label.append_child(&__scope.create_text(&self.label));
        trigger.append_child(&label);
        if !self.hide_chevron {
            let span = __scope.create_element("span");
            span.set_attribute(
                "class",
                "rinch-dropdown-menu__item-right rinch-dropdown-menu__sub-chevron",
            );
            let icon = self.chevron.unwrap_or(TablerIcon::ChevronRight);
            span.append_child(&render_tabler_icon(__scope, icon, TablerIconStyle::Outline));
            trigger.append_child(&span);
        }
        root.append_child(&trigger);

        // The offset probe: `left: var(--rinch-dropdown-menu-sub-offset)` in
        // the submenu (a positioned box), so its x less the submenu's is the
        // offset the cascade gives this submenu.
        let probe = __scope.create_element("span");
        probe.set_attribute("class", "rinch-dropdown-menu__sub-offset");
        probe.set_attribute("aria-hidden", "true");
        root.append_child(&probe);

        let sentinel = __scope.create_element("span");
        sentinel.set_attribute("class", "rinch-dropdown-menu__sub-viewport");
        sentinel.set_attribute("aria-hidden", "true");
        root.append_child(&sentinel);

        let flyout = __scope.create_element("div");
        flyout.set_attribute("class", "rinch-dropdown-menu__sub-dropdown");
        flyout.set_attribute("role", "menu");
        for child in children {
            flyout.append_child(child);
        }
        root.append_child(&flyout);

        let id = NEXT_SUB.with(|n| {
            let id = n.get();
            n.set(id + 1);
            id
        });
        root.set_attribute(SUB_ID_ATTR, &id.to_string());
        let sub = Rc::new(Sub {
            root: root.clone(),
            trigger: trigger.clone(),
            flyout,
            probe,
            sentinel,
            opened: Signal::new(false),
            is_open: Cell::new(false),
            opts: Opts {
                disabled: self.disabled,
                open_delay: self.open_delay,
                close_delay: self.close_delay,
                open_on_hover: self.open_on_hover,
                open_on_click: self.open_on_click,
                safe_triangle: self.safe_triangle,
                flip: self.flip,
                shift: self.shift,
                close_on_resize: self.close_on_resize,
            },
            open_timer: Cell::new(None),
            close_timer: Cell::new(None),
            on_row: Cell::new(false),
            exit_point: Cell::new(None),
            dismiss: RefCell::new(None),
            placement: RefCell::new(Placement::default()),
        });
        let doc = sub.root.doc_key();
        SUBS.with_mut(|s| s.push((id, doc, sub.clone())));
        {
            let weak = Rc::downgrade(&sub);
            __scope.on_cleanup(move || {
                if let Some(sub) = weak.upgrade() {
                    cancel(&sub.open_timer);
                    cancel(&sub.close_timer);
                    let released = sub.dismiss.borrow_mut().take();
                    drop(released);
                }
                // Dropped once the registry is let go.
                let removed = SUBS.with_mut(|s| {
                    let at = s.iter().position(|s| s.0 == id);
                    at.map(|at| s.remove(at))
                });
                drop(removed);
            });
        }

        arm_placement(&sub);

        // Hover: arm the open timer and start tracking the panel's pointer.
        {
            let weak = Rc::downgrade(&sub);
            let enter = __scope.register_handler(move || {
                let Some(sub) = weak.upgrade() else {
                    return;
                };
                install_panel_pointer(&sub);
                sub.on_row.set(true);
                if sub.is_open.get() {
                    cancel(&sub.close_timer);
                } else {
                    arm_open(&sub);
                }
            });
            trigger.set_attribute("data-onenter", &enter.0.to_string());
            // Enter and leave are the DOM's on both backends (#2648, #2671):
            // moving inside the row fires neither. The pointer crossing the
            // row, or leaving the window over it (#2672), clears this, and a
            // pending open then does not fire.
            let weak = Rc::downgrade(&sub);
            let leave = __scope.register_handler(move || {
                if let Some(sub) = weak.upgrade() {
                    sub.on_row.set(false);
                }
            });
            trigger.set_attribute("data-onleave", &leave.0.to_string());
        }

        // Press: open at once.
        {
            let weak = Rc::downgrade(&sub);
            let click = __scope.register_handler(move || {
                let Some(sub) = weak.upgrade() else {
                    return;
                };
                if sub.opts.open_on_click {
                    open(&sub, false);
                }
            });
            trigger.set_attribute("data-rid", &click.0.to_string());
        }

        // Keys: the row's ArrowRight/Enter/Space, the flyout's ArrowLeft.
        {
            let weak = Rc::downgrade(&sub);
            let keys = __scope.register_key_handler(move |k| {
                let Some(sub) = weak.upgrade() else {
                    return false;
                };
                if k.kind != KeyEventKind::Down || k.ctrl || k.alt || k.meta {
                    return false;
                }
                let Some(focused) = sub.root.active_element() else {
                    return false;
                };
                if focused.node_id() == sub.trigger.node_id() {
                    return match k.key.as_str() {
                        "ArrowRight" | "Enter" | " " => {
                            if !sub.opts.disabled {
                                open(&sub, true);
                            }
                            true
                        }
                        _ => false,
                    };
                }
                let in_flyout =
                    nearest_panel(&focused).is_some_and(|p| p.node_id() == sub.flyout.node_id());
                if in_flyout && matches!(k.key.as_str(), "ArrowLeft" | "Escape") {
                    close(&sub, true);
                    return true;
                }
                false
            });
            root.set_attribute("data-onkeydown", &keys.0.to_string());
        }

        root
    }
}
