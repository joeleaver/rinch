//! Keyboard navigation and Escape for `DropdownMenu` and `ContextMenu`
//! (issues #2169, #2170, #2214), shared with `DropdownMenuSub`'s flyouts.
//!
//! **What a key does, and where the defaults come from.** Chrome's own menus
//! (`ui/views/controls/menu/menu_controller.cc`, `menu_config.h`):
//!
//! - ArrowDown / ArrowUp move to the next / previous enabled item of the panel
//!   that holds the focus, wrapping at the ends (`arrow_key_selection_wraps =
//!   true`; `MenuKeyOptions::loop_focus`). With the focus outside the menu —
//!   a menu opened with the mouse has no selection — Down picks the root
//!   panel's first item and Up its last.
//! - Home / End pick the first / last (`MoveSelectionToFirstOrLastItem`).
//! - A letter or digit is type-ahead (`SelectByChar`): the items whose label
//!   starts with it, cycling from the focused one; a single match is
//!   activated (a submenu row opens its submenu).
//! - Escape closes the innermost open thing: a submenu's own dismiss entry is
//!   pushed when it opens, so it sits above the menu's (LIFO), and the menu
//!   closes on the next Escape. Focus goes back to the element that held it
//!   when the menu opened. The menu's `on_key` is offered that Escape first
//!   (#3442): `true` keeps the menu open.
//!
//! **How the keys get here.** While a menu is open it holds an open popup's
//! key entry ([`rinch_core::push_popup_key_handler`]), so its keys reach it
//! before any `on_app_key` listener of the app, whenever that was registered
//! (#3090). It is offered every key press wherever the focus is — a context
//! menu opened by a right press has no focused element inside it, and Chrome's
//! native one still takes the arrows. A stack of open menus makes the most
//! recently opened one the only one whose items the keys walk, so a menu
//! opened inside another's panel gets the keys first. Keys are declined while
//! a text field holds the focus (a filter field in a menu keeps its arrows and
//! its typing) or an editor in the panel does, or while an overlay opened over the menu does (`data-trap-focus`), and keys with
//! Ctrl, Alt or Meta are never taken. What a menu declines goes on to the app.
//! A registered widget or a render surface with the keyboard **inside the
//! panel** is offered each key before the menu; one outside is not. Who has
//! the keyboard is `NodeHandle::keyboard_holder`: any element, a render
//! surface's included, in any rinch root of the page.
//!
//! Enter, Space and Tab with the focus inside the menu are the menu's too, but
//! what they do is the backend's default (activate the focused element, move
//! the focus), so the entry answers `KeepForDefault`: the app's listeners are
//! passed over and the default runs.
//!
//! A shortcut that opened the menu and is still held repeats: those presses
//! (`held_since_open`) pick and activate nothing.
//!
//! A submenu row's own keys (ArrowRight / Enter / Space open it, ArrowLeft
//! closes the submenu the focus is in) are an element `onkeydown` on the
//! submenu (`dropdown_menu_sub.rs`), which the dispatch reaches before the
//! menu's key entry.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::events::{EventHandlerId, KeyEventData};
use rinch_core::{DismissHandle, PopupKeyAnswer, PopupKeyPress};

/// The classes of a menu panel: the element whose items the arrows walk.
pub(crate) const PANEL_CLASSES: [&str; 3] = [
    "rinch-dropdown-menu__dropdown",
    "rinch-context-menu__dropdown",
    "rinch-dropdown-menu__sub-dropdown",
];

/// The class every menu row carries (`DropdownMenuItem`, a submenu's row).
pub(crate) const ITEM_CLASS: &str = "rinch-dropdown-menu__item";

/// An escape hatch: offered every key press the menu itself would answer,
/// before it; `true` consumes the key.
///
/// Every key press that reaches the open menu: the navigation keys (arrows,
/// Home/End, type-ahead), Enter/Space on an item, any other key, and
/// **Escape** — with `close_on_escape` on, the menu's dismiss entry offers
/// Escape to the hook first and closes only when the hook declines (#3442);
/// with it off, Escape is offered to the hook at the same point and never
/// closes the menu. The app's own `on_app_key` listeners come after the menu,
/// so they hear only what it leaves (#3090). Releases are not offered.
/// Neither is a key something earlier took: the keyboard interceptor, the
/// focused element's own `onkeydown` (a submenu row's ArrowRight/Enter/Space,
/// ArrowLeft/Escape inside a submenu's flyout), or an overlay in front of the
/// menu — an open submenu included — that closes on Escape first.
pub type MenuKeyHook = Rc<dyn Fn(&KeyEventData) -> bool>;

/// The keyboard options a menu carries (its props of the same names).
#[derive(Clone)]
pub(crate) struct MenuKeyOptions {
    pub close_on_escape: bool,
    pub keyboard_nav: bool,
    pub loop_focus: bool,
    pub typeahead: bool,
    pub on_key: Option<MenuKeyHook>,
    /// Close when the focus leaves `menu_root` or the window loses the
    /// keyboard (#799): Tab past the last item, a click that focuses
    /// something outside, a programmatic focus elsewhere. `DropdownMenu`'s
    /// root holds its trigger and its panel; a `ContextMenu` opened by a right
    /// press holds no focus to lose, so it does not ask.
    pub close_on_focus_leave: bool,
}

pub(crate) fn has_class(node: &NodeHandle, class: &str) -> bool {
    node.get_attribute("class")
        .is_some_and(|c| c.split_whitespace().any(|t| t == class))
}

pub(crate) fn is_panel(node: &NodeHandle) -> bool {
    PANEL_CLASSES.iter().any(|c| has_class(node, c))
}

/// Let a press on the panel's plain parts (a label, a divider, a disabled row,
/// the padding) focus the panel, as Chrome's menus keep the keyboard: focusable,
/// and no Tab stop. Without it such a press leaves nothing focused, so a
/// `DropdownMenu` closed on it, a flyout's arrows walked the root panel, and the
/// focus was not given back to the opener (#3996).
pub(crate) fn hold_press_focus(panel: &NodeHandle) {
    panel.set_attribute("tabindex", "-1");
}

fn same_node(a: &NodeHandle, b: &NodeHandle) -> bool {
    a.node_id() == b.node_id() && a.doc_key() == b.doc_key()
}

/// Whether `ancestor` is `node` or one of its ancestors.
pub(crate) fn contains(ancestor: &NodeHandle, node: &NodeHandle) -> bool {
    if ancestor.doc_key() != node.doc_key() {
        return false;
    }
    let mut cur = Some(node.clone());
    while let Some(n) = cur {
        if n.node_id() == ancestor.node_id() {
            return true;
        }
        cur = n.parent_node();
    }
    false
}

/// The nearest menu panel at or above `node`.
pub(crate) fn nearest_panel(node: &NodeHandle) -> Option<NodeHandle> {
    let mut cur = Some(node.clone());
    while let Some(n) = cur {
        if is_panel(&n) {
            return Some(n);
        }
        cur = n.parent_node();
    }
    None
}

fn is_disabled(node: &NodeHandle) -> bool {
    node.get_attribute("disabled").is_some()
        || has_class(node, "rinch-dropdown-menu__item--disabled")
}

/// The enabled rows of `panel` in document order — not the rows of a
/// panel nested in it (a submenu's flyout, a nested `DropdownMenu`).
pub(crate) fn panel_items(panel: &NodeHandle) -> Vec<NodeHandle> {
    fn walk(node: &NodeHandle, out: &mut Vec<NodeHandle>) {
        for child in node.children() {
            if child.tag_name().is_none() {
                continue;
            }
            if is_panel(&child) {
                continue;
            }
            if has_class(&child, ITEM_CLASS) {
                // Not asked `is_rendered`: a flyout opened in this same
                // handler is not laid out yet on desktop, which answers from
                // the last resolve.
                if !is_disabled(&child) {
                    out.push(child);
                }
                continue;
            }
            walk(&child, out);
        }
    }
    let mut out = Vec::new();
    walk(panel, &mut out);
    out
}

/// Whether `node` takes typed text (its arrows and letters are its own).
fn takes_text(node: &NodeHandle) -> bool {
    match node.tag_name().map(|t| t.to_ascii_lowercase()).as_deref() {
        Some("textarea") => true,
        Some("input") => {
            let ty = node
                .get_attribute("type")
                .unwrap_or_default()
                .to_ascii_lowercase();
            !matches!(
                ty.as_str(),
                "button"
                    | "checkbox"
                    | "radio"
                    | "submit"
                    | "reset"
                    | "image"
                    | "range"
                    | "color"
                    | "file"
                    | "hidden"
            )
        }
        _ => node
            .get_attribute("contenteditable")
            .is_some_and(|v| v != "false"),
    }
}

/// The label a row is matched against by type-ahead.
fn label_of(item: &NodeHandle) -> String {
    fn find_label(node: &NodeHandle) -> Option<NodeHandle> {
        for child in node.children() {
            if has_class(&child, "rinch-dropdown-menu__item-label") {
                return Some(child);
            }
            if let Some(found) = find_label(&child) {
                return Some(found);
            }
        }
        None
    }
    find_label(item)
        .unwrap_or_else(|| item.clone())
        .text_content()
        .unwrap_or_default()
}

/// Activate a row as a click would: its handler, or, for a submenu row, open
/// the submenu and focus its first row.
fn activate(item: &NodeHandle) {
    if crate::dropdown_menu_sub::open_from_trigger(item, true) {
        return;
    }
    item.focus();
    if let Some(rid) = item
        .get_attribute("data-rid")
        .and_then(|v| v.parse::<usize>().ok())
    {
        rinch_core::events::dispatch_event(EventHandlerId(rid));
    }
}

/// The nearest overlay at or above `node` that holds the focus while open
/// (`trap_focus`: a `Modal`, a `Drawer`).
fn focus_trap_of(node: &NodeHandle) -> Option<NodeHandle> {
    let mut cur = Some(node.clone());
    while let Some(n) = cur {
        if n.get_attribute("data-trap-focus")
            .is_some_and(|v| rinch_core::dom::data_attr_is_on(&v))
        {
            return Some(n);
        }
        cur = n.parent_node();
    }
    None
}

/// Answer a press for the open menu `menu_root`, whose root panel is
/// `root_panel`. Escape is not asked here: it is the dismiss entry's. A menu
/// with another one open over it (not `topmost`) answers only for the element
/// focused inside it.
fn answer_press(
    menu_root: &NodeHandle,
    root_panel: &NodeHandle,
    press: PopupKeyPress<'_>,
    opts: &MenuKeyOptions,
    topmost: bool,
) -> PopupKeyAnswer {
    let k = press.key;
    if topmost
        && let Some(hook) = &opts.on_key
        && hook(k)
    {
        return PopupKeyAnswer::Consume;
    }
    if !opts.keyboard_nav || k.ctrl || k.alt || k.meta {
        return PopupKeyAnswer::Pass;
    }
    // Typing is the default action of a text field and an editor, so the menu
    // leaves them their keys, also a field of the web page around rinch
    // (#3985). (A widget or surface in the panel that answers keys itself has
    // been asked before this entry.) Of the editors only one in the panel: a
    // context menu opened over an editor keeps its arrows.
    let focused = root_panel.keyboard_holder();
    let typed_into = match &focused {
        Some(f) => {
            takes_text(f)
                || (f.get_attribute("data-pm-editor").is_some() && contains(root_panel, f))
        }
        None => root_panel.foreign_text_field_focused(),
    };
    if typed_into {
        return PopupKeyAnswer::Pass;
    }
    let walks = matches!(k.key.as_str(), "ArrowDown" | "ArrowUp" | "Home" | "End");
    if press.held_since_open && !walks {
        return PopupKeyAnswer::Pass;
    }
    if k.is_space() || matches!(k.key.as_str(), "Enter" | "Tab") {
        return match focused {
            Some(f) if contains(menu_root, &f) => PopupKeyAnswer::KeepForDefault,
            _ => PopupKeyAnswer::Pass,
        };
    }
    if topmost && walk_or_type(root_panel, focused, k, opts) {
        PopupKeyAnswer::Consume
    } else {
        PopupKeyAnswer::Pass
    }
}

/// The arrows, Home, End and type-ahead. `true` when the key was used.
fn walk_or_type(
    root_panel: &NodeHandle,
    focused: Option<NodeHandle>,
    k: &KeyEventData,
    opts: &MenuKeyOptions,
) -> bool {
    // The panel whose rows the key walks: the focus's own, or the root one.
    let panel = focused
        .as_ref()
        .filter(|f| contains(root_panel, f))
        .and_then(nearest_panel)
        .unwrap_or_else(|| root_panel.clone());
    let items = panel_items(&panel);
    if items.is_empty() {
        return false;
    }
    let cur = focused
        .as_ref()
        .and_then(|f| items.iter().position(|i| i.node_id() == f.node_id()));
    let last = items.len() - 1;
    let target = match k.key.as_str() {
        "ArrowDown" => Some(match cur {
            None => 0,
            Some(i) if i == last => {
                if opts.loop_focus {
                    0
                } else {
                    last
                }
            }
            Some(i) => i + 1,
        }),
        "ArrowUp" => Some(match cur {
            None => last,
            Some(0) => {
                if opts.loop_focus {
                    last
                } else {
                    0
                }
            }
            Some(i) => i - 1,
        }),
        "Home" => Some(0),
        "End" => Some(last),
        key if opts.typeahead && key.chars().count() == 1 => {
            let ch = key.chars().next().unwrap();
            if !ch.is_alphanumeric() {
                return false;
            }
            let ch = ch.to_lowercase().collect::<String>();
            let matches: Vec<usize> = items
                .iter()
                .enumerate()
                .filter(|(_, it)| label_of(it).trim_start().to_lowercase().starts_with(&ch))
                .map(|(i, _)| i)
                .collect();
            match matches.len() {
                0 => return true,
                1 => {
                    activate(&items[matches[0]]);
                    return true;
                }
                _ => Some(
                    cur.and_then(|c| matches.iter().copied().find(|&m| m > c))
                        .unwrap_or(matches[0]),
                ),
            }
        }
        _ => None,
    };
    match target {
        Some(i) => {
            items[i].focus();
            true
        }
        None => false,
    }
}

thread_local! {
    /// The open menus, most recently opened last. Only the last one walks
    /// its items.
    static OPEN_MENUS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    static NEXT_MENU: Cell<u64> = const { Cell::new(1) };
}

/// Hold the menu's keys and its Escape entry while `is_open`.
///
/// - `menu_root`: everything that is "the menu" for the focus return (its
///   panel and, for `DropdownMenu`, its target).
/// - `root_panel`: found when the menu opens (a caller may wrap it).
/// - `on_escape`: closes the menu; `None` leaves Escape (and a focus leave) to
///   the app.
pub(crate) fn arm_menu_keys(
    scope: &mut RenderScope,
    menu_root: NodeHandle,
    root_panel: Rc<dyn Fn() -> Option<NodeHandle>>,
    is_open: Rc<dyn Fn() -> bool>,
    opts: MenuKeyOptions,
    on_escape: Option<Rc<dyn Fn()>>,
) {
    struct Held {
        id: u64,
        keys: Option<DismissHandle>,
        dismiss: Option<DismissHandle>,
        focus_leave: Option<DismissHandle>,
        opener: Option<NodeHandle>,
        panel: Option<NodeHandle>,
    }
    let held: Rc<RefCell<Option<Held>>> = Rc::new(RefCell::new(None));

    fn release(h: Held) {
        OPEN_MENUS.with(|m| m.borrow_mut().retain(|&x| x != h.id));
        drop(h.keys);
        drop(h.dismiss);
        drop(h.focus_leave);
        // Back to the opener when the focus was left inside the menu, which
        // is closing (Chrome returns it there).
        if let (Some(panel), Some(opener)) = (h.panel, h.opener)
            && let Some(f) = panel.active_element()
            && contains(&panel, &f)
            && opener.is_connected()
        {
            opener.focus();
        }
    }

    let held_e = held.clone();
    scope.create_effect(rinch_core::leftovers::runs_again(move || {
        let open = is_open();
        let holding = held_e.borrow().is_some();
        if open && !holding {
            let id = NEXT_MENU.with(|n| {
                let id = n.get();
                n.set(id + 1);
                id
            });
            OPEN_MENUS.with(|m| m.borrow_mut().push(id));
            let panel = root_panel();
            let opener = menu_root.active_element();
            // Anchored at the panel, not `menu_root`: a `DropdownMenu`'s root
            // holds its target too, and a key entry in there is behind the
            // open panel.
            let keys = panel.clone().map(|panel| {
                let opts = opts.clone();
                let menu_root = menu_root.clone();
                let opened_in = menu_root.keyboard_holder().as_ref().and_then(focus_trap_of);
                rinch_core::reactive::unowned(|| {
                    rinch_core::push_popup_key_handler(&panel.clone(), move |press| {
                        let top = OPEN_MENUS.with(|m| m.borrow().last().copied());
                        let topmost = top == Some(id);
                        if press.key.key == "Escape" || !panel.is_rendered() {
                            return PopupKeyAnswer::Pass;
                        }
                        // A dialog opened over the menu has the keyboard.
                        if let Some(trap) = panel.keyboard_holder().as_ref().and_then(focus_trap_of)
                            && !opened_in.as_ref().is_some_and(|t| same_node(t, &trap))
                            && !contains(&trap, &panel)
                        {
                            return PopupKeyAnswer::Pass;
                        }
                        answer_press(&menu_root, &panel, press, &opts, topmost)
                    })
                })
            });
            let close = on_escape.clone().filter(|_| opts.close_on_escape);
            let dismiss = match &panel {
                Some(panel) if close.is_some() || opts.on_key.is_some() => {
                    let shown = panel.clone();
                    let hook = opts.on_key.clone();
                    Some(rinch_core::reactive::unowned(|| {
                        rinch_core::push_dismiss_handler_within(&menu_root, move || {
                            if !shown.is_rendered() {
                                return false;
                            }
                            // The hook is offered Escape before the menu
                            // closes on it (#3442); `true` keeps it open.
                            // No `OPEN_MENUS` check as the key entry has: the
                            // dismiss stack already asks the innermost open
                            // menu first (LIFO, and DOM nesting, #803).
                            // An Escape an input method composes with only
                            // closes: an entry that is here for the hook alone
                            // leaves it, as the key entry is not offered one.
                            if close.is_none() && rinch_core::dismiss_key_composing() {
                                return false;
                            }
                            if let (Some(hook), Some(k)) = (&hook, rinch_core::dismiss_key())
                                && hook(&k)
                            {
                                return true;
                            }
                            // Without `close_on_escape` (or an `on_close`) the
                            // entry is here for the hook alone.
                            let Some(close) = &close else {
                                return false;
                            };
                            close();
                            true
                        })
                    }))
                }
                _ => None,
            };
            // A key entry that takes no key: it is here for its
            // `on_focus_leave`, the focus-leave close (#799, the shape
            // `ColorInput`'s dropdown uses, #1572).
            let focus_leave = match &on_escape {
                Some(close) if opts.close_on_focus_leave => {
                    let close = close.clone();
                    Some(rinch_core::reactive::unowned(|| {
                        rinch_core::push_key_handler(&menu_root, |_| false, move || close())
                    }))
                }
                _ => None,
            };
            *held_e.borrow_mut() = Some(Held {
                id,
                keys,
                dismiss,
                focus_leave,
                opener,
                panel,
            });
        } else if !open && holding {
            let h = held_e.borrow_mut().take();
            if let Some(h) = h {
                release(h);
            }
        }
    }));
    scope.on_cleanup(move || {
        let h = held.borrow_mut().take();
        if let Some(h) = h {
            OPEN_MENUS.with(|m| m.borrow_mut().retain(|&x| x != h.id));
            drop(h.keys);
            drop(h.dismiss);
            drop(h.focus_leave);
        }
    });
}
