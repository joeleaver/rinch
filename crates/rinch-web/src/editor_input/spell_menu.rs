//! The menu over a misspelled word in the editor (#3067): the desktop's text
//! context menu ([`rinch::text_menu`]: the same rows, panel and look), shown
//! instead of the browser's own for a right press on a word the spellchecker
//! marked. A page cannot add entries to the browser's menu, and the browser
//! has no suggestions for text it does not edit.
//!
//! The press selects the word ([`select_word_for_menu`], after the caret rule)
//! and the browser's `contextmenu` for it, which comes at the press or at the
//! release depending on the platform, opens the menu ([`handle_contextmenu`]).
//! Every other right press, one beside the word included, keeps the browser's menu
//! ([`super::context_menu`]), and an app's `data-oncontextmenu` wins over both.
//!
//! The panel sits in a layer over the whole viewport, so that the page sees no
//! pointer while the menu is open, as under a native one: a press outside
//! closes it and does nothing else (a right one goes on to what is beneath),
//! and so does the wheel. An overlay that holds the editor hears of no press
//! either ([`press_beneath`]). Keys are taken ahead of everything else on the page
//! ([`handle_key`]). Whatever ends a menu cycle closes it too: focus moving,
//! the window losing it, a composition, the editor unmounting.
//!
//! **Nothing of the user's is lost or invented.** A row that acts on the word does
//! so only while the selection is still that word's text. Cut and Copy are the
//! browser's own commands ([`browser_command`]), so the text is on the system
//! clipboard before Cut deletes it, on an insecure origin too; Paste inserts only
//! text the browser really read there ([`paste`]).

use super::capture::capture_target;
use super::clipboard::copied_html_of;
use super::context_menu::{after, point_over_editor};
use super::pointer::text_range;
use super::*;
use crate::WebDocument;
use crate::event_delegation::clipboard::{can_read_system_text, read_system_text};
use rinch::text_menu::{self as menu, TextEditAction, TextMenuPanel, TextMenuRow, TextSpelling};
use rinch_core::dom::{CaretAffinity, DomLayout};
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_editor_core::serialize::slice_to_text;

/// What the browser's next `contextmenu` is for.
enum Awaited {
    /// The menu for the word a right press in this editor selected.
    Word(u64, String),
    /// Nothing: its press was the open menu's.
    Nothing,
}

struct OpenMenu {
    container_nid: u64,
    spelling: TextSpelling,
    doc: Rc<RefCell<WebDocument>>,
    layer: NodeId,
    panel: NodeId,
    items: Vec<TextMenuRow>,
    highlighted: Option<usize>,
    /// The layer's own `wheel` listener: one on the document could not keep
    /// the page from scrolling (it is passive there).
    _wheel: Closure<dyn FnMut(web_sys::Event)>,
}

thread_local! {
    static AWAITED: RefCell<Option<Awaited>> = const { RefCell::new(None) };
    static OPEN: RefCell<Option<OpenMenu>> = const { RefCell::new(None) };
}

const LAYER_STYLE: &str = "position: fixed; inset: 0; z-index: 9999; cursor: default;";

/// A right press at `pos`, after its caret rule and claimed by no app handler:
/// select the misspelled word there, if there is one under the pointer, and
/// answer whether its menu is to be shown rather than the browser's. `pos` is the
/// nearest caret position, which blank space beside the word has too, so the
/// point `at` has to be on the word itself.
pub(super) fn select_word_for_menu(
    handle: &EditorHandle,
    doc: &web_sys::Document,
    container_nid: u64,
    pos: Pos,
    at: (f32, f32),
) -> bool {
    let on_word = handle
        .misspelling_at(pos)
        .is_some_and(|m| covers(handle, doc, container_nid, (m.from, m.to), at));
    if !on_word {
        return false;
    }
    let Some(word) = handle.select_misspelling(pos) else {
        return false;
    };
    AWAITED.with(|a| *a.borrow_mut() = Some(Awaited::Word(container_nid, word.word)));
    true
}

/// Whether the text from `from` to `to` covers the viewport point: across, a box
/// of its own (a wrapped word has one per line); up and down, the whole line box
/// that box is on, leading included, as on the desktop. A `Range`'s rects alone
/// are the glyphs' content area.
fn covers(
    handle: &EditorHandle,
    doc: &web_sys::Document,
    container_nid: u64,
    (from, to): (Pos, Pos),
    (x, y): (f32, f32),
) -> bool {
    let (x, y) = (f64::from(x), f64::from(y));
    let Some(rects) = text_range(handle, doc, from, to).and_then(|r| r.get_client_rects()) else {
        return false;
    };
    let mut lines = None;
    (0..rects.length())
        .filter_map(|i| rects.item(i))
        .filter(|r| r.left() <= x && x < r.right())
        .any(|r| {
            let middle = r.top() + r.height() / 2.0;
            let (top, bottom) = lines
                .get_or_insert_with(|| line_boxes(handle, container_nid, from, to))
                .iter()
                .filter(|(top, bottom)| *top <= middle && middle < *bottom)
                .fold((r.top(), r.bottom()), |(t, b), (top, bottom)| {
                    (t.min(*top), b.max(*bottom))
                });
            top <= y && y < bottom
        })
}

/// The line boxes `(top, bottom)`, in viewport coordinates, of the lines the
/// characters from `from` to `to`, inside one textblock, are on
/// ([`DomLayout::query_line_boxes`]).
fn line_boxes(handle: &EditorHandle, container_nid: u64, from: Pos, to: Pos) -> Vec<(f64, f64)> {
    let carets: Vec<(u64, usize)> = (from.0..to.0)
        .filter_map(|p| handle.caret_address(Pos(p)))
        .collect();
    let Some(&(block, _)) = carets.first() else {
        return Vec::new();
    };
    let asked: Vec<(usize, CaretAffinity)> = carets
        .iter()
        .map(|&(_, byte)| (byte, CaretAffinity::Downstream))
        .collect();
    let measured = (|| {
        let container = node_by_nid(container_nid)?;
        let web_doc = crate::roots::web_doc(crate::root_doc_of(Some(&container))?)?;
        let el = node_by_nid(block)?.dyn_into::<web_sys::Element>().ok()?;
        let block_top = el.get_bounding_client_rect().top();
        let boxes = web_doc.try_borrow().ok()?.query_line_boxes(block, &asked);
        Some(
            boxes
                .into_iter()
                .flatten()
                .map(|(top, height)| {
                    let top = block_top + f64::from(top);
                    (top, top + f64::from(height))
                })
                .collect(),
        )
    })();
    measured.unwrap_or_default()
}

/// Whether `selection` is exactly the text `word`. What a collaborator's edit
/// under the open menu, or while the clipboard is read, may have changed; asked
/// of the text and not of the spellchecker's mark, which an edit elsewhere in the
/// paragraph takes away until the paragraph is checked again.
fn is_word(handle: &EditorHandle, selection: &Selection, word: &str) -> bool {
    matches!(selection, Selection::Text(_))
        && handle
            .doc()
            .slice(selection.from().0, selection.to().0)
            .is_ok_and(|slice| slice_to_text(&slice) == word)
}

/// The browser's `contextmenu`: the misspelled word's menu opens at it.
/// Answers whether the browser's own menu is to stay closed.
pub(super) fn handle_contextmenu(event: &web_sys::MouseEvent, doc: &web_sys::Document) -> bool {
    if !cfg!(feature = "spellcheck") {
        return false; // no word is ever marked, and the menu is not linked in
    }
    if is_open() {
        return true;
    }
    match AWAITED.with(|a| a.borrow_mut().take()) {
        None => false,
        Some(Awaited::Nothing) => true,
        Some(Awaited::Word(container_nid, word)) => {
            let (x, y) = (event.client_x() as f32, event.client_y() as f32);
            point_over_editor(doc, x, y, container_nid)
                && registry::editor_for(container_nid)
                    .is_some_and(|h| is_word(&h, &h.selection(), &word))
                && open(doc, container_nid, word, (x, y)).is_some()
        }
    }
}

pub(crate) fn is_open() -> bool {
    OPEN.with(|o| o.borrow().is_some())
}

fn open(doc: &web_sys::Document, container_nid: u64, word: String, at: (f32, f32)) -> Option<()> {
    let window = doc.default_view()?;
    let container = node_by_nid(container_nid)?;
    let web_doc = crate::roots::web_doc(crate::root_doc_of(Some(&container))?)?;
    // A page computes the suggestions here and now, so none come later.
    let spelling = menu::spelling_for(word, |_| {})?;
    super::install::ensure_style(doc, "data-rinch-text-menu", menu::TEXT_CONTEXT_MENU_CSS);

    let mut d = web_doc.borrow_mut();
    let body = d.body();
    let layer = d.create_element("div");
    d.set_attribute(layer, "style", LAYER_STYLE);
    d.append_child(body, layer);
    let mut panel =
        TextMenuPanel::build(&mut *d, layer, rinch_editor_core::keymap::host_is_macos());
    // A marked word is in an editor that takes edits, and is selected: every
    // edit row applies, but the page may have no way to read the clipboard.
    let applies = |action| action != TextEditAction::Paste || can_read_system_text();
    let items = panel.show(&mut *d, at, applies, Some(&spelling));
    let panel = NodeId(panel.panel_id);
    let size = node_by_nid(panel.0)?
        .dyn_into::<web_sys::Element>()
        .ok()?
        .get_bounding_client_rect();
    let side = |v: Result<JsValue, JsValue>| v.ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    let (left, top) = menu::keep_inside(
        at,
        (size.width() as f32, size.height() as f32),
        (side(window.inner_width()), side(window.inner_height())),
    );
    d.set_style(panel, "left", &format!("{left}px"));
    d.set_style(panel, "top", &format!("{top}px"));
    drop(d);

    let wheel = Closure::wrap(Box::new(|e: web_sys::Event| {
        e.prevent_default();
        close();
    }) as Box<dyn FnMut(web_sys::Event)>);
    node_by_nid(layer.0)?
        .add_event_listener_with_callback("wheel", wheel.as_ref().unchecked_ref())
        .ok()?;
    OPEN.with(|o| {
        *o.borrow_mut() = Some(OpenMenu {
            container_nid,
            spelling,
            doc: web_doc,
            layer,
            panel,
            items,
            highlighted: None,
            _wheel: wheel,
        })
    });
    Some(())
}

/// Close the menu, and wait for none. Idempotent; the focus stays where it is.
pub(super) fn close() {
    AWAITED.with(|a| a.borrow_mut().take());
    take_open();
}

fn take_open() -> Option<OpenMenu> {
    let open = OPEN.with(|o| o.borrow_mut().take())?;
    match open.doc.try_borrow_mut() {
        Ok(mut d) => d.discard_node(open.layer),
        // Closed from inside a change of the document itself: right after it.
        Err(_) => {
            let (doc, layer) = (open.doc.clone(), open.layer);
            after(0, move || doc.borrow_mut().discard_node(layer));
        }
    }
    Some(open)
}

/// Where in the open menu an event landed.
enum Hit {
    Item(usize),
    Panel,
    Outside,
}

fn hit(open: &OpenMenu, event: &web_sys::Event) -> Hit {
    let mut row = None;
    let mut cur = event
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Node>().ok());
    while let Some(node) = cur {
        if let Some(NodeId(nid)) = get_nid(&node) {
            row = row.or_else(|| open.items.iter().position(|r| r.node_id == nid));
            if nid == open.panel.0 {
                return row.map_or(Hit::Panel, Hit::Item);
            }
        }
        cur = node.parent_node();
    }
    Hit::Outside
}

/// What a `pointerdown` while the menu is open lands on for the rest of the page:
/// nothing (the press is the menu's, or only closes it), except that a right press
/// outside the menu is one on what is beneath.
pub(crate) fn press_beneath(event: &web_sys::PointerEvent) -> Option<web_sys::Element> {
    let layer = OPEN.with(|o| {
        let o = o.borrow();
        let open = o.as_ref()?;
        let outside = is_context_press(event) && matches!(hit(open, event), Hit::Outside);
        outside.then_some(open.layer)
    })?;
    let layer = node_by_nid(layer.0)?;
    layer
        .owner_document()?
        .elements_from_point(event.client_x() as f32, event.client_y() as f32)
        .iter()
        .filter_map(|v| v.dyn_into::<web_sys::Element>().ok())
        .find(|el| !layer.contains(Some(el)) && !el.has_attribute("data-pm-capture"))
}

/// A `mousedown` while the menu is open: on an enabled row it runs it, outside it
/// closes the menu. Answers whether the press is the menu's; a right press outside is
/// not, and opens the menu of what is beneath.
pub(super) fn handle_press(event: &web_sys::MouseEvent) -> bool {
    let Some(hit) = OPEN.with(|o| {
        let o = o.borrow();
        let open = o.as_ref()?;
        Some(match hit(open, event) {
            Hit::Item(row) if !open.items[row].enabled => Hit::Panel,
            hit => hit,
        })
    }) else {
        return false;
    };
    let context = is_context_press(event);
    match hit {
        Hit::Outside if context => {
            close();
            return false;
        }
        Hit::Outside => close(),
        Hit::Item(row) => run(row),
        Hit::Panel => {}
    }
    if context {
        AWAITED.with(|a| *a.borrow_mut() = Some(Awaited::Nothing));
    }
    true
}

/// A `mousemove` while the menu is open highlights the row under it. Answers
/// whether the menu is open.
pub(super) fn handle_move(event: &web_sys::MouseEvent) -> bool {
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let Some(open) = o.as_mut() else {
            return false;
        };
        if let Hit::Item(row) = hit(open, event)
            && open.items[row].enabled
        {
            highlight(open, Some(row));
        }
        true
    })
}

fn highlight(open: &mut OpenMenu, row: Option<usize>) {
    menu::move_highlight(
        &mut *open.doc.borrow_mut(),
        &open.items,
        &mut open.highlighted,
        row,
    );
}

/// A key while the menu is open: every one is the menu's, as on the desktop
/// (an input method's is not, and its composition closes the menu). Answers
/// whether it was.
pub(crate) fn handle_key(event: &web_sys::KeyboardEvent) -> bool {
    if !is_open() || event.is_composing() || event.key_code() == 229 {
        return false;
    }
    let chosen = OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let open = o.as_mut()?;
        let from = open.highlighted;
        let to = match event.key().as_str() {
            "ArrowDown" => menu::next_row(&open.items, from, 1),
            "ArrowUp" => menu::next_row(&open.items, from, -1),
            "Home" => menu::next_row(&open.items, None, 1),
            "End" => menu::next_row(&open.items, None, -1),
            "Enter" | " " => return from,
            _ => return None,
        };
        highlight(open, to);
        None
    });
    if let Some(row) = chosen {
        run(row);
    } else if event.key() == "Escape" {
        close();
    }
    true
}

/// Close the menu and do what row `row` says to the editor it was opened for.
fn run(row: usize) {
    let Some(open) = take_open() else {
        return;
    };
    let Some(handle) = registry::editor_for(open.container_nid) else {
        return;
    };
    // The word may have gone, or the selection moved, under the open menu (a
    // collaborator's edit): then there is nothing to act on.
    let word = open.spelling.word;
    let word_is_there = || is_word(&handle, &handle.selection(), &word);
    match open.items[row].action {
        TextEditAction::Suggestion(i) if word_is_there() => {
            handle.insert_text(&open.spelling.suggestions[i]);
        }
        TextEditAction::AddToDictionary => {
            rinch::spellcheck::runtime::add_to_dictionary(&word);
        }
        TextEditAction::Cut if word_is_there() => browser_command("cut", open.container_nid),
        TextEditAction::Copy if word_is_there() => browser_command("copy", open.container_nid),
        TextEditAction::Paste if word_is_there() => paste(handle, open.container_nid, word),
        TextEditAction::SelectAll => {
            handle.command("selectAll");
        }
        _ => {}
    }
    refresh_caret();
}

/// Cut or copy as the browser's own menu does: `execCommand` fires the event at
/// the capture textarea, whose listeners (`clipboard::on_cut`, `on_copy`) hand it
/// the selection and only then delete. It needs the press or key being handled,
/// but no secure origin; a browser that refuses fires no event, so nothing is
/// copied and nothing deleted (measured in Chrome 159 and Firefox 162). Not the
/// async clipboard API, whose answer comes after the text may have changed.
fn browser_command(name: &str, container_nid: u64) {
    let Some(ta) = capture_target() else {
        return;
    };
    let Some(doc) = ta.owner_document() else {
        return;
    };
    // The event goes to whatever has the focus: never cut another field's text.
    if focused_editor() != Some(container_nid) || doc.active_element().as_deref() != Some(&*ta) {
        return;
    }
    if let Some(doc) = doc.dyn_ref::<web_sys::HtmlDocument>() {
        let _ = doc.exec_command(name);
    }
}

/// Paste over `word`, the selection, once the browser lets the page read the
/// clipboard (it may ask the user). Only the text really read there goes in, with
/// the html an editor of this page copied it with. Nothing changes when the read
/// is refused, or when by then the word is no longer there, the editor is gone or
/// it takes no edits.
fn paste(handle: EditorHandle, container_nid: u64, word: String) {
    let anchor = handle.anchor_selection();
    read_system_text(move |read| {
        let Some(text) = read.filter(|t| !t.is_empty()) else {
            return;
        };
        let Some(selection) = anchor
            .selection()
            .filter(|selection| is_word(&handle, selection, &word))
        else {
            return;
        };
        if registry::editor_for(container_nid).is_none() || handle.refuses_edits() {
            return;
        }
        let html = copied_html_of(&text);
        handle.set_selection(selection);
        handle.paste(&PasteContent::new(Some(text), html));
        refresh_caret();
    });
}
