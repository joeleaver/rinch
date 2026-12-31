//! The menu over a misspelled word (#3067): what it offers, what each row does,
//! and that Cut, Copy and Paste neither lose nor invent text.

use super::*;
use crate::support::clipboard;
use rinch::components::{Popover, PopoverDropdown, PopoverTarget};
use rinch_core::{Component, Signal};
use rinch_editor_core::serialize::node_to_html;
use rinch_editor_core::{Pos, Selection};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;

impl Fx {
    /// A right press on character `ch` of the first element matching
    /// `selector`, and the browser's `contextmenu` for it. Answers whether
    /// the browser's own menu was kept closed.
    fn right_press(&self, selector: &str, ch: u32) -> bool {
        let el = self.editor().query_selector(selector).unwrap().unwrap();
        let mut text: web_sys::Node = el.into();
        while let Some(first) = text.first_child() {
            text = first;
        }
        let range = document().create_range().unwrap();
        range.set_start(&text, ch).unwrap();
        range.set_end(&text, ch + 1).unwrap();
        let r = range.get_bounding_client_rect();
        let (x, y) = (r.left() + r.width() * 0.3, r.top() + r.height() / 2.0);
        right_press_at(x, y)
    }

    /// The document as html, without the marks' spans.
    fn html(&self) -> String {
        node_to_html(&self.handle.doc())
    }

    fn undo(&self) {
        assert!(self.handle.command("undo"));
    }
}

/// A right press at the point and the browser's `contextmenu` for it; answers
/// whether the browser's own menu was kept closed.
fn right_press_at(x: f64, y: f64) -> bool {
    press_at(x, y, 2);
    mouse_at("contextmenu", x, y, 2)
}

/// A press and release of `button` at the point, as a browser sends them: the
/// `pointerdown`, the `mousedown`, the releases. Answers whether the
/// `mousedown` was prevented.
fn press_at(x: f64, y: f64, button: i16) -> bool {
    pointer_at("pointerdown", x, y, button);
    let taken = mouse_at("mousedown", x, y, button);
    pointer_at("pointerup", x, y, button);
    mouse_at("mouseup", x, y, button);
    taken
}

fn pointer_at(name: &str, x: f64, y: f64, button: i16) {
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_pointer_id(1);
    init.set_is_primary(true);
    init.set_pointer_type("mouse");
    init.set_client_x(x as i32);
    init.set_client_y(y as i32);
    init.set_button(button);
    let ev = web_sys::PointerEvent::new_with_event_init_dict(name, &init).unwrap();
    let target = document().element_from_point(x as f32, y as f32).unwrap();
    target.dispatch_event(&ev).unwrap();
}

/// A mouse event of `button` on what is at the point; answers whether its
/// default was prevented.
fn mouse_at(name: &str, x: f64, y: f64, button: i16) -> bool {
    let init = web_sys::MouseEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_client_x(x as i32);
    init.set_client_y(y as i32);
    init.set_detail(1);
    init.set_button(button);
    let ev = web_sys::MouseEvent::new_with_mouse_event_init_dict(name, &init).unwrap();
    let target = document().element_from_point(x as f32, y as f32).unwrap();
    !target.dispatch_event(&ev).unwrap()
}

/// A key on whatever has the focus.
fn key(name: &str) {
    let init = web_sys::KeyboardEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_key(name);
    let ev = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init).unwrap();
    let on = document().active_element().unwrap();
    assert!(
        !on.dispatch_event(&ev).unwrap(),
        "{name} was not the menu's"
    );
}

/// The rows of the open menu, in order; empty when none is open.
fn menu_rows() -> Vec<web_sys::Element> {
    let rows = document()
        .query_selector_all(".rinch-tcm-panel .rinch-tcm-item")
        .unwrap();
    (0..rows.length())
        .map(|i| rows.item(i).unwrap().unchecked_into::<web_sys::Element>())
        .filter(|row| style_of(row, "display") != "none")
        .collect()
}

fn menu_labels() -> Vec<String> {
    menu_rows()
        .iter()
        .map(|row| {
            let label = row.query_selector(".rinch-tcm-label").unwrap().unwrap();
            label.text_content().unwrap()
        })
        .collect()
}

/// Press the menu's row called `label`.
fn choose(label: &str) {
    let at = menu_labels().iter().position(|l| l == label);
    let row = &menu_rows()[at.unwrap_or_else(|| panic!("no row {label:?}"))];
    let r = row.get_bounding_client_rect();
    let (x, y) = (r.left() + 12.0, r.top() + r.height() / 2.0);
    assert!(press_at(x, y, 0), "the press is the menu's");
    assert!(menu_rows().is_empty(), "the menu closed");
}

/// #3067: a right press on a marked word selects it and opens rinch's menu,
/// the desktop's, in place of the browser's. A suggestion is one undo step,
/// keeps the word's marks and reaches a collaborator; "Add to dictionary"
/// clears the word everywhere; elsewhere, and under an app's own menu, the
/// press is what it was.
#[page_test]
async fn a_right_press_on_a_misspelled_word_offers_its_corrections() {
    const EDIT: [&str; 4] = ["Cut", "Copy", "Paste", "Select all"];
    configure(with_dictionaries());
    let fx = mount("<p>the <strong>helo</strong> wrld</p>", None);
    let other = mount("<p>a helo</p>", None);
    // A collaborator, its deltas delivered after each edit as a transport does.
    #[cfg(feature = "collaboration")]
    let peer_html = {
        let peer = create_editor();
        let sent = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let outbox = sent.clone();
        let snapshot = fx
            .handle
            .start_collaboration_host(move |delta| outbox.borrow_mut().push(delta))
            .unwrap();
        peer.start_collaboration_guest(&snapshot, |_| {}).unwrap();
        move || {
            for delta in sent.take() {
                peer.collab_receive(&delta);
            }
            node_to_html(&peer.doc())
        }
    };
    other.press();
    fx.press();
    assert_eq!(fx.marked_when(&["helo", "wrld"]).await, ["helo", "wrld"]);
    assert_eq!(other.marked_when(&["helo"]).await, ["helo"]);
    let before = fx.html();

    // A correct word keeps the browser's menu.
    assert!(!fx.right_press("p", 1));
    assert!(menu_rows().is_empty());

    // So does the blank rest of the line beside a marked word, though the
    // nearest caret position is the word's end.
    let p = fx.editor().query_selector("p").unwrap().unwrap();
    let line = p.get_bounding_client_rect();
    let y = line.top() + line.height() / 2.0;
    assert!(!right_press_at(line.right() - 20.0, y));
    assert!(menu_rows().is_empty());

    assert!(fx.right_press("strong", 2), "the browser's menu showed too");
    let labels = menu_labels();
    let (offered, rest) = labels.split_at(labels.len() - 5);
    assert_eq!(offered[0], "hello");
    assert_eq!(rest[0], "Add to dictionary");
    assert_eq!(rest[1..], EDIT);
    assert_eq!(fx.handle.selected_misspelling().unwrap().word, "helo");
    let panel = document().query_selector(".rinch-tcm-panel").unwrap();
    assert!(panel.unwrap().get_bounding_client_rect().width() >= 200.0);

    choose("hello");
    assert_eq!(fx.html(), before.replace("helo", "hello"), "its marks kept");
    #[cfg(feature = "collaboration")]
    assert_eq!(peer_html(), fx.html(), "the collaborator has it");
    assert_eq!(fx.marked(), ["wrld"]);
    fx.undo();
    assert_eq!(fx.html(), before, "one undo step");
    #[cfg(feature = "collaboration")]
    assert_eq!(peer_html(), before);
    assert_eq!(fx.marked_when(&["helo", "wrld"]).await, ["helo", "wrld"]);

    // By the keyboard: Escape leaves the word alone, Enter runs the row.
    assert!(fx.right_press("strong", 2));
    key("Escape");
    assert!(menu_rows().is_empty());
    assert_eq!(fx.html(), before);
    assert!(fx.right_press("strong", 2));
    key("ArrowDown");
    key("Enter");
    assert_eq!(fx.html(), before.replace("helo", "hello"));
    fx.undo();
    assert_eq!(fx.marked_when(&["helo", "wrld"]).await, ["helo", "wrld"]);

    // A press outside closes it and is no press on the page.
    assert!(fx.right_press("strong", 2));
    let caret = other.handle.selection();
    let at = other.editor().get_bounding_client_rect();
    assert!(press_at(at.right() - 20.0, at.top() + 5.0, 0));
    assert!(menu_rows().is_empty());
    assert_eq!(
        other.handle.selection(),
        caret,
        "the press reached the page"
    );

    assert!(fx.right_press("strong", 2));
    choose("Add to dictionary");
    assert_eq!(fx.marked(), ["wrld"]);
    assert!(other.marked().is_empty(), "in every editor, in every root");
    assert_eq!(fx.html(), before);

    // An app's own menu wins, as on the desktop.
    let ran = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = ran.clone();
    let id = rinch_core::events::register_handler(std::rc::Rc::new(move || seen.set(true)));
    fx.editor()
        .parent_element()
        .unwrap()
        .set_attribute("data-oncontextmenu", &id.0.to_string())
        .unwrap();
    fx.right_press(".pm-spell-error", 1);
    assert!(menu_rows().is_empty());
    assert!(ran.get(), "the app's menu did not open");
    drop((fx, other));

    in_a_popover().await;
}

/// #4008: the word's whole height on its line opens its menu, leading included,
/// and no more: not the blank beside it, not the line above.
#[page_test]
async fn the_menu_counts_the_words_whole_line_height() {
    configure(with_dictionaries());
    let css = document().create_element("style").unwrap();
    css.set_text_content(Some(
        ".tall p { line-height: 3 } .sizes strong { font-size: 32px } \
         .narrow { width: 12ch; line-height: 3 }",
    ));
    document().head().unwrap().append_child(&css).unwrap();

    // (wrapper class, html, lines in the paragraph, the line `helo` is on).
    for (class, html, lines, line) in [
        ("", "<p>helo the</p>", 1, 0),
        ("tall", "<p>helo the</p>", 1, 0),
        ("sizes", "<p>helo <strong>the</strong></p>", 1, 0),
        ("narrow", "<p>the cat the helo</p>", 2, 1),
    ] {
        let fx = mount(html, Some(("class", class)));
        fx.press();
        assert_eq!(fx.marked_when(&["helo"]).await, ["helo"], "{class}");
        let span = fx.editor().query_selector(".pm-spell-error").unwrap();
        let glyphs = span.unwrap().get_bounding_client_rect();
        let p = fx.editor().query_selector("p").unwrap().unwrap();
        let p = p.get_bounding_client_rect();
        let height = p.height() / f64::from(lines);
        let top = p.top() + height * f64::from(line);
        let x = glyphs.left() + glyphs.width() * 0.3;
        assert!(glyphs.top() > top + 1.5, "{class}: no leading above");

        // Beside the word, and on the line above it.
        assert!(!right_press_at(p.right() - 5.0, top + 1.0), "{class}");
        if line > 0 {
            assert!(!right_press_at(x, top - 2.0), "{class}: the line above");
        }
        for y in [top + 1.0, top + height - 1.0] {
            assert!(right_press_at(x, y), "{class}: at {y}, line from {top}");
            assert_eq!(menu_labels()[0], "hello", "{class}");
            key("Escape");
        }
    }
    css.remove();
}

/// An open `Popover` that holds the editor stays open for a press on the menu
/// and for one that only closes it.
async fn in_a_popover() {
    configure(with_dictionaries());
    let open = Signal::new(true);
    let fx = mount_in("<p>the helo</p>", move |scope, editor| {
        let text = scope.create_text("target");
        let target = PopoverTarget.render(scope, &[text]);
        let dropdown = PopoverDropdown.render(scope, &[editor]);
        Popover {
            opened_fn: Some(Rc::new(move || open.get())),
            onclose: Some(rinch_core::Callback::new(move || open.set(false))),
            position: "bottom-start".into(),
            width: "300px".into(),
            ..Default::default()
        }
        .render(scope, &[target, dropdown])
    });
    sleep(300).await; // the opening transition
    fx.press();
    assert_eq!(fx.marked_when(&["helo"]).await, ["helo"]);
    let blank = fx.editor().get_bounding_client_rect();
    let blank = (blank.right() + 100.0, blank.top() + 5.0);

    assert!(fx.right_press(".pm-spell-error", 2));
    choose("hello");
    assert!(open.get(), "choosing a row closed the popover");
    assert_eq!(fx.html(), "<p>the hello</p>");
    fx.undo();
    assert_eq!(fx.marked_when(&["helo"]).await, ["helo"]);

    assert!(fx.right_press(".pm-spell-error", 2));
    press_at(blank.0, blank.1, 0);
    assert!(menu_rows().is_empty());
    assert!(open.get(), "closing the menu closed the popover");

    // A right press beside the menu goes on to what is beneath it: the page.
    assert!(fx.right_press(".pm-spell-error", 2));
    press_at(blank.0, blank.1, 2);
    assert!(menu_rows().is_empty());
    assert!(!open.get(), "the press beneath was no press outside");
}

/// What `navigator.clipboard` answers a read with.
fn clipboard_answering(read: js_sys::Promise) -> web_sys::Clipboard {
    let clipboard = js_sys::Object::new();
    let read = Closure::<dyn FnMut() -> js_sys::Promise>::new(move || read.clone());
    js_sys::Reflect::set(&clipboard, &"readText".into(), read.as_ref()).unwrap();
    read.forget();
    clipboard.unchecked_into()
}

/// Puts the browser's own clipboard and `execCommand` back.
struct Restore;

impl Drop for Restore {
    fn drop(&mut self) {
        rinch_clipboard::__set_clipboard_source(None);
        let _ = js_sys::Reflect::delete_property(&document(), &"execCommand".into());
    }
}

/// The menu's Paste puts in what the system clipboard holds, or nothing: never
/// what the page copied before, and not over anything but the word it was
/// chosen for.
#[page_test]
async fn paste_inserts_only_what_the_clipboard_holds() {
    let _restore = Restore;
    const BEFORE: &str = "<p>the <strong>helo</strong> wrld</p>";
    configure(with_dictionaries());
    let fx = mount(BEFORE, None);
    fx.press();
    assert_eq!(fx.marked_when(&["helo", "wrld"]).await, ["helo", "wrld"]);
    // The menu's Paste, the clipboard answering `read`; the word is what it was
    // for the next one.
    let paste = |read: Result<&str, &str>| {
        let read = match read {
            Ok(text) => js_sys::Promise::resolve(&JsValue::from_str(text)),
            Err(why) => js_sys::Promise::reject(&JsValue::from_str(why)),
        };
        rinch_clipboard::__set_clipboard_source(Some(Some(clipboard_answering(read))));
        assert!(fx.right_press("strong", 2));
        choose("Paste");
    };

    // The page copied something, and its buffers hold it: "OLD", in an editor.
    let old = mount("<p><em>OLD</em></p>", None);
    old.press();
    old.handle.command("selectAll");
    let dt = web_sys::DataTransfer::new().unwrap();
    let copy = clipboard::clipboard_event("copy", &dt);
    let focused = document().active_element().unwrap();
    focused.dispatch_event(&copy).unwrap();
    assert_eq!(dt.get_data("text/plain").unwrap(), "OLD");
    rinch_clipboard::copy_html("<em>OLD</em>", Some("OLD")).unwrap();

    paste(Err("NotAllowedError"));
    sleep(50).await;
    assert_eq!(fx.html(), BEFORE, "refused, and something went in");

    // No clipboard to read: the row is there, greyed, and does nothing.
    rinch_clipboard::__set_clipboard_source(Some(None));
    assert!(fx.right_press("strong", 2));
    let at = menu_labels().iter().position(|l| l == "Paste").unwrap();
    let row = &menu_rows()[at];
    assert!(row.has_attribute("data-disabled"));
    let r = row.get_bounding_client_rect();
    assert!(press_at(r.left() + 12.0, r.top() + 5.0, 0));
    key("Escape");
    sleep(50).await;
    assert_eq!(fx.html(), BEFORE);

    // Read: its text; and with the formatting only when it is the text copied.
    paste(Ok("new"));
    sleep(50).await;
    assert_eq!(fx.html(), "<p>the new wrld</p>");
    fx.undo();
    assert_eq!(fx.marked_when(&["helo", "wrld"]).await, ["helo", "wrld"]);
    paste(Ok("OLD"));
    sleep(50).await;
    assert!(fx.html().contains("<em>OLD</em>"), "{}", fx.html());
    fx.undo();
    assert_eq!(fx.marked_when(&["helo", "wrld"]).await, ["helo", "wrld"]);

    // While the browser asks, the editor stops taking edits, or the word changes.
    paste(Ok("new"));
    fx.handle.set_read_only(true);
    sleep(50).await;
    assert_eq!(fx.html(), BEFORE);
    fx.handle.set_read_only(false);
    assert_eq!(fx.marked_when(&["helo", "wrld"]).await, ["helo", "wrld"]);
    paste(Ok("new"));
    let word = fx.handle.selection();
    fx.handle
        .set_selection(Selection::cursor(Pos(word.from().0 + 2)));
    assert!(fx.handle.insert_text("XX"));
    let changed = fx.html();
    sleep(50).await;
    assert_eq!(fx.html(), changed, "pasted over another word");
}

/// The menu's Cut deletes the word only as the browser takes it to the system
/// clipboard (`execCommand`, which needs no secure origin), and only while the
/// selection is still the word.
#[page_test]
async fn cut_deletes_only_what_reached_the_clipboard() {
    let _restore = Restore;
    const BEFORE: &str = "<p>the <strong>helo</strong> wrld</p>";
    configure(with_dictionaries());
    // As on an http page.
    rinch_clipboard::__set_clipboard_source(Some(None));
    let fx = mount(BEFORE, None);
    fx.press();
    assert_eq!(fx.marked_when(&["helo", "wrld"]).await, ["helo", "wrld"]);

    // The browser's `execCommand`: refusing, it fires nothing; allowed (a real
    // press, which a test cannot make), it fires the event at the focus.
    let allowed = Rc::new(Cell::new(false));
    let taken = Rc::new(RefCell::new(Vec::<String>::new()));
    let (may, log) = (allowed.clone(), taken.clone());
    let exec = Closure::<dyn FnMut(String) -> bool>::new(move |name: String| {
        if may.get() {
            let dt = web_sys::DataTransfer::new().unwrap();
            let ev = clipboard::clipboard_event(&name, &dt);
            let focused = document().active_element().unwrap();
            focused.dispatch_event(&ev).unwrap();
            let text = dt.get_data("text/plain").unwrap();
            log.borrow_mut().push(format!("{name}:{text}"));
        }
        may.get()
    });
    js_sys::Reflect::set(&document(), &"execCommand".into(), exec.as_ref()).unwrap();

    for row in ["Cut", "Copy"] {
        assert!(fx.right_press("strong", 2));
        choose(row);
        sleep(50).await;
        assert_eq!(fx.html(), BEFORE, "{row}, refused");
    }

    allowed.set(true);
    assert!(fx.right_press("strong", 2));
    choose("Copy");
    assert_eq!(fx.html(), BEFORE);
    assert!(fx.right_press("strong", 2));
    choose("Cut");
    assert_eq!(taken.take(), ["copy:helo", "cut:helo"]);
    assert!(!fx.html().contains("helo"));
    fx.undo();
    assert_eq!(fx.html(), BEFORE);
    assert_eq!(fx.marked_when(&["helo", "wrld"]).await, ["helo", "wrld"]);

    // The word changed under the open menu: nothing to cut.
    assert!(fx.right_press("strong", 2));
    let word = fx.handle.selection();
    fx.handle
        .set_selection(Selection::text(word.from(), Pos(word.to().0 - 1)));
    choose("Cut");
    assert!(taken.borrow().is_empty());
    assert_eq!(fx.html(), BEFORE);
}
