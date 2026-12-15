//! Browser-driven tests for the editor's right-click menu on the web (issue #814).
//!
//! Run with a chromedriver matching the installed Chrome:
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown
//! ```
//!
//! The editor's surface is deliberately not `contenteditable`, so the browser's
//! own `contextmenu` hit test used to find a plain element there and build the
//! menu for one: no Paste, no Cut. rinch draws no menu of its own on the web
//! (a page's paste needs `navigator.clipboard.readText()`, which prompts), so
//! the fix is CodeMirror 5's: at the right-button press the hidden capture
//! `<textarea>` is **parked under the pointer**, the browser's hit test finds an
//! editable, and the menu it builds is the editing one. Its Paste / Cut / Copy
//! then fire the ordinary clipboard events on the (still focused) textarea,
//! which the editor already answers from the model.
//!
//! **What can and cannot be measured here.** Chrome's menu is not in the DOM,
//! so no fixture sees it. What a fixture can see is everything the menu is
//! built from: `document.elementFromPoint` at the press point at `contextmenu`
//! time (Chrome hit-tests there to choose the menu), the textarea's own
//! selection (Copy and Cut are offered only while the field has one), and the
//! clipboard / `beforeinput` events the menu's items fire, which are dispatched
//! here synthetically at the element the real ones target. A real right press
//! through chromedriver's Actions API was measured separately (see the PR)
//! to confirm that Chrome's own `contextmenu` dispatch targets the parked
//! textarea.
//!
//! Every fixture mounts a real editor through `rinch_web::mount_into`, focuses
//! it with a genuine `mousedown`, and checks that the capture textarea exists
//! and holds focus before asserting anything — a fixture that dispatched events
//! into an unmounted page would exercise no rinch listener at all.

use crate::page_frame::page_test;
use rinch_core::dom::RenderScope;
use rinch_core::element::ThemeProviderProps;
use rinch_editor_core::{Pos, Selection};
use rinch_web::{EditorHandle, RootHandle, create_editor};
use std::cell::Cell;
use std::rc::Rc;
use wasm_bindgen::JsCast;

use crate::clipboard;

mod afterwards;
mod commands;
mod menu_key;
mod parking;
mod targets;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

/// Marks a fixture's host so a later test can purge one a failed test left in
/// the body (a failed assertion never reaches its own `teardown`).
const HOST_MARKER: &str = "data-test-host-814";

/// The two-paragraph document every fixture edits, and its positions:
/// paragraph 1 opens at 0 and its text runs 1..=16, paragraph 2 opens at 17
/// and its text starts at 18. "world" is 7..12, "Second" is 18..24.
const CONTENT: &str = "<p>Hello world one</p><p>Second paragraph here</p>";
const WORLD: (usize, usize) = (7, 12);

/// A link and an image, for the link / image rule. Paragraph 1's text runs
/// 1..21 — "Hello " 1..7, the link's "link text" 7..16, " here" 16..21 — and
/// paragraph 2 opens at 22: "img " is 23..27, the image is the node at 27, " end"
/// follows from 28.
const LINK_IMAGE: &str = "<p>Hello <a href=\"https://example.com/x\">link text</a> here</p>\
    <p>img <img src=\"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAABgAAAAYCAIAAABvFaqvAAAAH0lEQVR4nGM4ISdHFcQwatCoQaMGjRo0atCoQQNvEADGtUkfvb3KfwAAAABJRU5ErkJggg==\"> end</p>";
const LINK: (usize, usize) = (7, 16);
const IMAGE_AT: usize = 27;

/// A horizontal rule between two paragraphs — a leaf with no caret position of
/// its own. The rule is the node at 17; paragraph 2 opens at 18.
const RULE: &str = "<p>Hello world one</p><hr><p>Second paragraph here</p>";
const RULE_AT: usize = 17;

/// A document that ends with a horizontal rule: Select All there leaves the head
/// after the rule, with no caret rect and no node outline.
const ENDS_WITH_RULE: &str = "<p>above</p><hr>";

/// The zero-width space the parked field starts and ends with.
const SENTINEL: char = '\u{200b}';

struct Fixture {
    root: RootHandle,
    host: web_sys::Element,
    handle: EditorHandle,
    /// Dispatches of the `data-oncontextmenu` handler the app-menu fixture wraps
    /// the editor in (0 for every other fixture).
    app_menu: Rc<Cell<u32>>,
    /// The `(mouse_x, mouse_y)` of the click context that handler last saw.
    app_menu_at: Rc<Cell<(f32, f32)>>,
    /// What `context_menu_from_keyboard()` answered that handler last time.
    app_menu_keyboard: Rc<Cell<bool>>,
}

impl Fixture {
    fn mount() -> Self {
        Self::mount_with(false)
    }

    /// `app_menu`: wrap the editor in a `<div>` carrying a live
    /// `data-oncontextmenu` handler.
    fn mount_with(app_menu: bool) -> Self {
        Self::mount_content(CONTENT, app_menu)
    }

    /// Mount an editor holding `content`, optionally under an app menu handler.
    fn mount_content(content: &str, app_menu: bool) -> Self {
        rinch_web::set_suppress_native_context_menu(false);
        if let Ok(stale) = document().query_selector_all(&format!("[{HOST_MARKER}]")) {
            for i in 0..stale.length() {
                if let Some(node) = stale.item(i)
                    && let Ok(el) = node.dyn_into::<web_sys::Element>()
                {
                    el.remove();
                }
            }
        }
        let host = document().create_element("div").unwrap();
        host.set_attribute(HOST_MARKER, "").unwrap();
        // A fixed font so the char geometry the fixtures click on is stable.
        host.set_attribute(
            "style",
            "font-family: monospace; font-size: 16px; line-height: 24px; padding: 20px;",
        )
        .unwrap();
        document().body().unwrap().append_child(&host).unwrap();
        let handle = create_editor();
        assert!(handle.load_html(content));
        let count = Rc::new(Cell::new(0u32));
        let counter = count.clone();
        let menu_at = Rc::new(Cell::new((f32::NAN, f32::NAN)));
        let seen_at = menu_at.clone();
        let keyboard = Rc::new(Cell::new(false));
        let seen_keyboard = keyboard.clone();
        let mounted = handle.clone();
        let root = rinch_web::mount_into(
            &host,
            ThemeProviderProps::default(),
            move |scope: &mut RenderScope| {
                let editor = mounted.mount(scope);
                if app_menu {
                    let wrapper = scope.create_element("div");
                    wrapper.set_attribute("id", "app-menu");
                    let id = scope.register_handler(move || {
                        counter.set(counter.get() + 1);
                        let ctx = rinch_core::events::get_click_context();
                        seen_at.set((ctx.mouse_x, ctx.mouse_y));
                        seen_keyboard.set(rinch_core::events::context_menu_from_keyboard());
                    });
                    wrapper.set_attribute("data-oncontextmenu", &id.0.to_string());
                    wrapper.append_child(&editor);
                    wrapper
                } else {
                    editor
                }
            },
        );
        Self {
            root,
            host,
            handle,
            app_menu: count,
            app_menu_at: menu_at,
            app_menu_keyboard: keyboard,
        }
    }

    /// The editor's paragraphs.
    fn paragraph(&self, i: u32) -> web_sys::Element {
        document()
            .query_selector_all("[data-pm-editor] p")
            .unwrap()
            .item(i)
            .unwrap_or_else(|| panic!("no paragraph {i}"))
            .dyn_into()
            .unwrap()
    }

    /// The viewport centre of character `ch` of paragraph `p`, counted across the
    /// paragraph's text nodes (a link's text is a node of its own).
    fn point(&self, p: u32, ch: u32) -> (f32, f32) {
        let (text, off) = text_at(&self.paragraph(p), ch);
        let range = document().create_range().unwrap();
        range.set_start(&text, off).unwrap();
        range.set_end(&text, off + 1).unwrap();
        let r = range.get_bounding_client_rect();
        (
            (r.x() + r.width() / 2.0) as f32,
            (r.y() + r.height() / 2.0) as f32,
        )
    }

    /// The editor's text, block by block — the view projects the model, so
    /// this is the document.
    fn text(&self) -> String {
        let ps = document().query_selector_all("[data-pm-editor] p").unwrap();
        (0..ps.length())
            .map(|i| ps.item(i).unwrap().text_content().unwrap_or_default())
            .collect::<Vec<_>>()
            .join("|")
    }

    /// The hidden capture textarea (created on the first editor focus).
    fn capture(&self) -> web_sys::HtmlTextAreaElement {
        document()
            .query_selector("textarea[data-pm-capture]")
            .unwrap()
            .expect("the capture textarea exists once an editor was focused")
            .dyn_into()
            .unwrap()
    }

    /// Focus the editor with a genuine left press at `(x, y)` and prove the
    /// capture target exists and holds focus — the positive control every
    /// fixture rests on.
    fn focus_at(&self, (x, y): (f32, f32)) {
        mouse("mousedown", x, y, 0);
        mouse("mouseup", x, y, 0);
        let ta = self.capture();
        assert!(
            document().active_element().as_deref() == Some(ta.as_ref()),
            "positive control: a left press must focus the capture textarea"
        );
    }

    /// The browser's right-press sequence at `(x, y)`: `mousedown` (button 2),
    /// then the `contextmenu` it fires at whatever is under the pointer **by
    /// then** — the hit test Chrome's own dispatch performs after the press
    /// handlers ran — then `mouseup`. Returns the `contextmenu` event, for its
    /// `defaultPrevented`, and the tag it targeted.
    fn right_press(&self, (x, y): (f32, f32)) -> (web_sys::MouseEvent, String) {
        mouse("mousedown", x, y, 2);
        let target = under(x, y);
        let tag = target.tag_name();
        let ev = mouse_on(&target, "contextmenu", x, y, 2);
        mouse("mouseup", x, y, 2);
        (ev, tag)
    }

    fn teardown(self) {
        rinch_web::set_suppress_native_context_menu(false);
        self.root.unmount();
        self.host.remove();
    }
}

/// `document.elementFromPoint` — the browser's own answer to "what is under the
/// pointer", which is what its `contextmenu` hit test asks.
fn under(x: f32, y: f32) -> web_sys::Element {
    document()
        .element_from_point(x, y)
        .unwrap_or_else(|| panic!("nothing under ({x}, {y})"))
}

fn is_capture(el: &web_sys::Element) -> bool {
    el.has_attribute("data-pm-capture")
}

/// Dispatch a mouse event at whatever is under `(x, y)`, as the browser would.
fn mouse(name: &str, x: f32, y: f32, button: i16) -> web_sys::MouseEvent {
    let target = under(x, y);
    mouse_on(&target, name, x, y, button)
}

fn mouse_on(
    target: &web_sys::Element,
    name: &str,
    x: f32,
    y: f32,
    button: i16,
) -> web_sys::MouseEvent {
    mouse_with_ctrl(target, name, x, y, button, false)
}

fn mouse_with_ctrl(
    target: &web_sys::Element,
    name: &str,
    x: f32,
    y: f32,
    button: i16,
    ctrl: bool,
) -> web_sys::MouseEvent {
    let init = web_sys::MouseEventInit::new();
    init.set_ctrl_key(ctrl);
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_button(button);
    init.set_buttons(if button == 2 { 2 } else { 1 });
    init.set_client_x(x as i32);
    init.set_client_y(y as i32);
    let ev = web_sys::MouseEvent::new_with_mouse_event_init_dict(name, &init).unwrap();
    target.dispatch_event(&ev).unwrap();
    ev
}

/// A `copy` / `cut` / `paste` on `el` carrying a fresh `DataTransfer`, as the
/// menu's items fire it on the focused editable.
fn clipboard(el: &web_sys::Element, name: &str, plain: Option<&str>) -> web_sys::DataTransfer {
    let dt = web_sys::DataTransfer::new().unwrap();
    if let Some(text) = plain {
        dt.set_data("text/plain", text).unwrap();
    }
    let ev = clipboard::clipboard_event(name, &dt);
    el.dispatch_event(&ev).unwrap();
    dt
}

fn keydown(el: &web_sys::Element, key: &str) {
    let init = web_sys::KeyboardEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_key(key);
    init.set_code(key);
    let ev = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init).unwrap();
    el.dispatch_event(&ev).unwrap();
}

/// A `keydown` / `keyup` of `key` on `el`, with Shift when `shift`.
fn key_event(el: &web_sys::Element, name: &str, key: &str, shift: bool) -> web_sys::KeyboardEvent {
    let init = web_sys::KeyboardEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_key(key);
    init.set_code(key);
    init.set_shift_key(shift);
    let ev = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict(name, &init).unwrap();
    el.dispatch_event(&ev).unwrap();
    ev
}

/// The text node holding character `ch` of `el`'s text, and `ch`'s offset in it.
fn text_at(el: &web_sys::Element, ch: u32) -> (web_sys::Node, u32) {
    fn walk(node: &web_sys::Node, ch: u32, seen: &mut u32) -> Option<(web_sys::Node, u32)> {
        let kids = node.child_nodes();
        for i in 0..kids.length() {
            let kid = kids.item(i)?;
            if kid.node_type() == web_sys::Node::TEXT_NODE {
                let len = kid
                    .text_content()
                    .unwrap_or_default()
                    .encode_utf16()
                    .count() as u32;
                if ch < *seen + len {
                    return Some((kid, ch - *seen));
                }
                *seen += len;
            } else if let Some(found) = walk(&kid, ch, seen) {
                return Some(found);
            }
        }
        None
    }
    walk(el, ch, &mut 0).unwrap_or_else(|| panic!("no character {ch} in <{}>", el.tag_name()))
}

/// The viewport x of the caret boundary before character `ch` of `el`'s text.
fn caret_x(el: &web_sys::Element, ch: u32) -> f32 {
    let (text, off) = text_at(el, ch);
    let range = document().create_range().unwrap();
    range.set_start(&text, off).unwrap();
    range.set_end(&text, off).unwrap();
    range.get_bounding_client_rect().x() as f32
}

fn centre(el: &web_sys::Element) -> (f32, f32) {
    let r = el.get_bounding_client_rect();
    (
        (r.x() + r.width() / 2.0) as f32,
        (r.y() + r.height() / 2.0) as f32,
    )
}

/// The editor's `<img>`, once it has decoded and has a box to press on.
async fn loaded_image() -> web_sys::Element {
    for _ in 0..100 {
        if let Some(img) = document().query_selector("[data-pm-editor] img").unwrap()
            && img.get_bounding_client_rect().width() > 0.0
        {
            return img;
        }
        sleep(20).await;
    }
    panic!("the editor's image never got a box");
}

/// The editor's horizontal rule.
fn rule() -> web_sys::Element {
    document()
        .query_selector("[data-pm-editor] hr")
        .unwrap()
        .expect("the editor's horizontal rule")
}

/// Make `navigator.platform` report `value` (`None` restores the real one), for the
/// fixtures that stand in for macOS.
fn fake_platform(value: Option<&str>) {
    let nav: js_sys::Object =
        js_sys::Reflect::get(&web_sys::window().unwrap(), &"navigator".into())
            .unwrap()
            .unchecked_into();
    match value {
        Some(v) => {
            let desc = js_sys::Object::new();
            js_sys::Reflect::set(&desc, &"value".into(), &v.into()).unwrap();
            js_sys::Reflect::set(&desc, &"configurable".into(), &true.into()).unwrap();
            js_sys::Object::define_property(&nav, &"platform".into(), &desc);
        }
        None => {
            js_sys::Reflect::delete_property(&nav, &"platform".into()).unwrap();
        }
    }
}

fn composition(el: &web_sys::Element, name: &str, data: &str) {
    let init = web_sys::CompositionEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_data(data);
    let ev = web_sys::CompositionEvent::new_with_event_init_dict(name, &init).unwrap();
    el.dispatch_event(&ev).unwrap();
}

/// Resolve after `ms` — the timers the menu cycle runs on are real timers.
async fn sleep(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        web_sys::window()
            .unwrap()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms)
            .unwrap();
    });
    wasm_bindgen_futures::JsFuture::from(promise).await.unwrap();
}

fn selection_span(ta: &web_sys::HtmlTextAreaElement) -> (u32, u32) {
    (
        ta.selection_start().unwrap().unwrap(),
        ta.selection_end().unwrap().unwrap(),
    )
}
