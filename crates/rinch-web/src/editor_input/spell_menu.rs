//! The menu over a misspelled word in the editor (#3067): the desktop's text
//! context menu ([`rinch::text_menu`]: the same rows, panel and look), shown
//! instead of the browser's own for a right press on a word the spellchecker
//! marked. A page cannot add entries to the browser's menu, and the browser
//! has no suggestions for text it does not edit.
//!
//! The press selects the word ([`select_word_for_menu`], after the caret rule)
//! and the browser's `contextmenu` for it, which comes at the press or at the
//! release depending on the platform, opens the menu ([`handle_contextmenu`]).
//! Every other right press keeps the browser's menu
//! ([`super::context_menu`]), and an app's `data-oncontextmenu` wins over both.
//!
//! The panel sits in a layer over the whole viewport, so that the page sees no
//! pointer while the menu is open, as under a native one: a press outside
//! closes it and does nothing else (a right one goes on to what is beneath),
//! and so does the wheel. Keys are taken ahead of everything else on the page
//! ([`handle_key`]). Whatever ends a menu cycle closes it too: focus moving,
//! the window losing it, a composition, the editor unmounting.

use super::context_menu::{after, point_over_editor};
use super::*;
use crate::WebDocument;
use rinch::text_menu::{self as menu, TextEditAction, TextMenuPanel, TextMenuRow, TextSpelling};
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_editor_view::Misspelling;

/// What the browser's next `contextmenu` is for.
enum Awaited {
    /// The menu for the word a right press in this editor selected.
    Word(u64, Misspelling),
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
/// select the misspelled word there, if there is one, and answer whether its
/// menu is to be shown rather than the browser's.
pub(super) fn select_word_for_menu(handle: &EditorHandle, container_nid: u64, pos: Pos) -> bool {
    let Some(word) = handle.select_misspelling(pos) else {
        return false;
    };
    AWAITED.with(|a| *a.borrow_mut() = Some(Awaited::Word(container_nid, word)));
    true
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
                    .is_some_and(|h| h.selected_misspelling().as_ref() == Some(&word))
                && open(doc, container_nid, word.word, (x, y)).is_some()
        }
    }
}

fn is_open() -> bool {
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
    // edit row applies.
    let items = panel.show(&mut *d, at, |_| true, Some(&spelling));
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

/// A `mousedown` while the menu is open: on a row it runs it, outside it closes
/// the menu. Answers whether the press is the menu's; a right press outside is
/// not, and opens the menu of what is beneath.
pub(super) fn handle_press(event: &web_sys::MouseEvent) -> bool {
    let Some(hit) = OPEN.with(|o| o.borrow().as_ref().map(|open| hit(open, event))) else {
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
    // collaborator's edit): then there is nothing to correct.
    let word_is_there =
        || handle.selected_misspelling().map(|m| m.word).as_ref() == Some(&open.spelling.word);
    match open.items[row].action {
        TextEditAction::Suggestion(i) if word_is_there() => {
            handle.insert_text(&open.spelling.suggestions[i]);
        }
        TextEditAction::AddToDictionary => {
            rinch::spellcheck::runtime::add_to_dictionary(&open.spelling.word);
        }
        TextEditAction::Cut => {
            if copy(&handle) {
                handle.command("deleteSelection");
            }
        }
        TextEditAction::Copy => {
            copy(&handle);
        }
        TextEditAction::Paste => paste(handle),
        TextEditAction::SelectAll => {
            handle.command("selectAll");
        }
        _ => {}
    }
    refresh_caret();
}

// `rinch-clipboard` is a dependency on wasm only; the host builds this crate
// just to check it.
#[cfg(not(target_arch = "wasm32"))]
fn copy(_: &EditorHandle) -> bool {
    false
}

#[cfg(not(target_arch = "wasm32"))]
fn paste(_: EditorHandle) {}

#[cfg(target_arch = "wasm32")]
fn copy(handle: &EditorHandle) -> bool {
    handle
        .selection_clipboard()
        .is_some_and(|(html, text)| rinch_clipboard::copy_html(html, Some(&text)).is_ok())
}

/// Paste over the selection as it is now, once the browser lets the page read
/// the clipboard (it may ask the user). It hands over text; when that is what
/// the page last copied or was last pasted, the html that came with it goes in.
#[cfg(target_arch = "wasm32")]
fn paste(handle: EditorHandle) {
    use rinch_clipboard::{ClipboardResult, paste_html, paste_text, paste_text_async};
    let known = paste_text().ok();
    let html = paste_html().ok();
    let anchor = handle.anchor_selection();
    let id = rinch_core::park_main_callback::<ClipboardResult<String>>(move |read| {
        if let Ok(text) = read
            && let Some(selection) = anchor.selection()
        {
            let html = html.filter(|_| known.as_ref() == Some(&text));
            handle.set_selection(selection);
            handle.paste(&PasteContent::new(Some(text), html));
            refresh_caret();
        }
    });
    paste_text_async(move |read| rinch_core::resume_main_callback(id, read));
}
