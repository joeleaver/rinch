//! A composed word takes the marks it was begun with: those waiting for it
//! (Bold pressed with nothing selected, then the word), or those of the text it
//! is written over.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- editor::editor_waiting_marks::
//! ```
//!
//! The rules are the core's and are pinned natively. What only a browser can show
//! is the web glue's half: a composition ends in the hidden field, and the edit is
//! read back from there (`editor_input/mirror.rs`). It used to set the selection
//! to where the caret already was before it inserted, which drops waiting marks as
//! any caret move does.

use crate::page_frame::page_test;
use rinch_core::dom::RenderScope;
use rinch_core::element::ThemeProviderProps;
use rinch_editor_core::{Pos, Selection};
use rinch_web::{EditorHandle, RootHandle, create_editor};
use wasm_bindgen::JsCast;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

struct Fixture {
    root: RootHandle,
    host: web_sys::Element,
    handle: EditorHandle,
}

impl Fixture {
    /// An editor over `html` that holds the keyboard, with `from..to` selected.
    fn new(html: &str, from: usize, to: usize) -> Self {
        let host = document().create_element("div").unwrap();
        document().body().unwrap().append_child(&host).unwrap();
        let handle = create_editor();
        assert!(handle.load_html(html));
        let mounted = handle.clone();
        let root = rinch_web::mount_into(
            &host,
            ThemeProviderProps::default(),
            move |scope: &mut RenderScope| mounted.mount(scope),
        );
        handle.focus();
        let f = Self { root, host, handle };
        f.select(from, to);
        assert!(
            document().active_element().as_deref() == Some(f.field().as_ref()),
            "control: the editor holds the keyboard"
        );
        f
    }

    fn select(&self, from: usize, to: usize) {
        self.handle
            .set_selection(Selection::text(Pos(from), Pos(to)));
        // The field follows the selection in the caret pass the focus runs.
        self.handle.focus();
    }

    fn field(&self) -> web_sys::HtmlTextAreaElement {
        document()
            .query_selector("textarea[data-pm-capture]")
            .unwrap()
            .expect("the capture textarea")
            .dyn_into()
            .unwrap()
    }

    fn composition(&self, name: &str, data: &str) {
        let init = web_sys::CompositionEventInit::new();
        init.set_bubbles(true);
        init.set_data(data);
        let ev = web_sys::CompositionEvent::new_with_event_init_dict(name, &init).unwrap();
        self.field().dispatch_event(&ev).unwrap();
    }

    /// Compose `word` as a browser does: it goes into the field over what is
    /// selected there, and the composition ends.
    fn compose(&self, word: &str) {
        let field = self.field();
        self.composition("compositionstart", "");
        self.composition("compositionupdate", word);
        let at = |v: Result<Option<u32>, _>| v.unwrap().unwrap() as usize;
        let (from, to) = (at(field.selection_start()), at(field.selection_end()));
        // ASCII throughout, so UTF-16 offsets are byte offsets.
        let text = field.value();
        field.set_value(&format!("{}{word}{}", &text[..from], &text[to..]));
        let end = (from + word.len()) as u32;
        field.set_selection_range(end, end).unwrap();
        self.composition("compositionend", word);
    }

    /// The document's HTML, and the end of the test.
    fn html(self) -> String {
        self.handle.command("selectAll");
        let (html, _) = self.handle.selection_clipboard().expect("text to copy");
        self.root.unmount();
        self.host.remove();
        html
    }
}

fn assert_holds(html: &str, part: &str) {
    assert!(html.contains(part), "no {part:?} in {html:?}");
}

#[page_test]
fn a_composed_word_takes_the_mark_pressed_before_it() {
    let f = Fixture::new("<p>old </p>", 5, 5);
    f.handle.command("toggleBold");
    f.compose("new");
    assert_holds(&f.html(), "old <strong>new</strong>");
}

#[page_test]
fn a_composed_word_is_plain_after_the_mark_is_taken_off() {
    let f = Fixture::new("<p><strong>old</strong></p>", 4, 4);
    f.handle.command("toggleBold");
    f.compose("new");
    assert_holds(&f.html(), "<strong>old</strong>new");
}

/// The diff of the field alone would put this "l" after the second one.
#[page_test]
fn a_composed_letter_like_its_neighbours_goes_in_at_the_caret() {
    let f = Fixture::new("<p>Hello</p>", 4, 4);
    f.handle.command("toggleBold");
    f.compose("l");
    assert_holds(&f.html(), "Hel<strong>l</strong>lo");
}

#[page_test]
fn a_word_composed_over_a_bold_selection_is_bold() {
    let f = Fixture::new("<p>an <strong>old</strong> one</p>", 4, 7);
    f.compose("new");
    assert_holds(&f.html(), "an <strong>new</strong> one");
}

/// The rule this keeps: moving the caret drops a waiting mark.
#[page_test]
fn a_caret_move_still_drops_the_waiting_mark() {
    let f = Fixture::new("<p>old </p>", 5, 5);
    f.handle.command("toggleBold");
    f.select(2, 2);
    f.select(5, 5);
    f.compose("new");
    let html = f.html();
    assert_holds(&html, "old new");
    assert!(!html.contains("strong"), "{html:?}");
}
