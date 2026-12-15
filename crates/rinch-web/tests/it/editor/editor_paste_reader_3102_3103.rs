//! #3102 and #3103 in the page's editor DOM.
//!
//! - #3102: `<hr><p>X</p>` pasted (a real `paste` event on the capture
//!   textarea, the default path) at the start of `<h2 data-id="k">ab</h2>`
//!   shows a rule and then the heading, holding `Xab` and keeping its
//!   attribute, as Chrome's own paste does. It used to show an empty heading,
//!   the rule, and a paragraph `Xab`.
//! - #3100: two paragraphs pasted the same way into the middle of
//!   `<h2 data-id="k">abcd</h2>` show two headings, `ab1` and `2cd`, both
//!   with the attribute, as Chrome's own paste does. The second used to be a
//!   paragraph.
//! - #3103: a paragraph whose space after its last `<br>` is kept by
//!   `white-space: pre-wrap !important` or `white-space-collapse: preserve`,
//!   or whose last `<br>` has a `<wbr>` after it, is drawn as two lines, as
//!   Chrome draws that markup. They used to be one.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- editor::editor_paste_reader_3102_3103::
//! ```

use crate::clipboard;
use crate::page_frame::page_test;
use rinch_core::dom::RenderScope;
use rinch_core::element::ThemeProviderProps;
use rinch_editor_core::{Pos, Selection};
use rinch_web::{EditorHandle, RootHandle, create_editor};
use wasm_bindgen::JsCast;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

const HOST_MARKER: &str = "data-test-host-paste-reader-3102";
/// The host's line height, in CSS pixels.
const LINE: f64 = 24.0;

struct Fixture {
    root: RootHandle,
    host: web_sys::Element,
    handle: EditorHandle,
}

impl Fixture {
    /// One editor over `content`.
    fn new(content: &str) -> Self {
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
        host.set_attribute(
            "style",
            "font-family: monospace; font-size: 16px; line-height: 24px; padding: 20px; width: 400px;",
        )
        .unwrap();
        document().body().unwrap().append_child(&host).unwrap();
        let handle = create_editor();
        assert!(handle.load_html(content));
        let mounted = handle.clone();
        let root = rinch_web::mount_into(
            &host,
            ThemeProviderProps::default(),
            move |scope: &mut RenderScope| mounted.mount(scope),
        );
        Self { root, host, handle }
    }

    /// Focus the editor with a real press on the middle of the first
    /// character of `selector`.
    fn focus(&self, selector: &str) {
        let block = self
            .host
            .query_selector(&format!("[data-pm-editor] {selector}"))
            .unwrap()
            .expect("the block");
        let text = block.first_child().expect("its text");
        let range = document().create_range().unwrap();
        range.set_start(&text, 0).unwrap();
        range.set_end(&text, 1).unwrap();
        let r = range.get_bounding_client_rect();
        let (x, y) = (
            (r.x() + r.width() / 2.0) as f32,
            (r.y() + r.height() / 2.0) as f32,
        );
        mouse("mousedown", x, y);
        mouse("mouseup", x, y);
        assert!(
            document().active_element().as_deref() == Some(self.capture().as_ref()),
            "positive control: a left press must focus the capture textarea"
        );
    }

    fn capture(&self) -> web_sys::HtmlTextAreaElement {
        document()
            .query_selector("textarea[data-pm-capture]")
            .unwrap()
            .expect("the capture textarea exists once an editor was focused")
            .dyn_into()
            .unwrap()
    }

    /// A `paste` on the capture textarea carrying `text/plain` and
    /// `text/html`, as the browser fires it. Answers whether the editor took
    /// it.
    fn paste(&self, plain: &str, html: &str) -> bool {
        let dt = web_sys::DataTransfer::new().unwrap();
        dt.set_data("text/plain", plain).unwrap();
        dt.set_data("text/html", html).unwrap();
        let ev = clipboard::clipboard_event("paste", &dt);
        self.capture().dispatch_event(&ev).unwrap();
        ev.default_prevented()
    }

    /// The editor's blocks in the page: each one's tag, text and `data-id`.
    fn blocks(&self) -> Vec<(String, String, Option<String>)> {
        let editor = self
            .host
            .query_selector("[data-pm-editor]")
            .unwrap()
            .expect("the editor");
        std::iter::successors(editor.first_element_child(), |el| el.next_element_sibling())
            // A `<div>` there is the view's own, not a block: no block of
            // these documents is written as one.
            .filter(|el| el.tag_name() != "DIV")
            .map(|el| {
                (
                    el.tag_name().to_ascii_lowercase(),
                    el.text_content().unwrap_or_default(),
                    el.get_attribute("data-id"),
                )
            })
            .collect()
    }

    /// How many lines the page draws the first paragraph in.
    fn paragraph_lines(&self) -> f64 {
        let p = self
            .host
            .query_selector("[data-pm-editor] p")
            .unwrap()
            .expect("the paragraph");
        (p.get_bounding_client_rect().height() / LINE).round()
    }

    fn teardown(self) {
        self.root.unmount();
        self.host.remove();
    }
}

fn mouse(name: &str, x: f32, y: f32) {
    let target = document()
        .element_from_point(x, y)
        .unwrap_or_else(|| panic!("nothing under ({x}, {y})"));
    let init = web_sys::MouseEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_button(0);
    init.set_buttons(1);
    init.set_detail(1);
    init.set_client_x(x as i32);
    init.set_client_y(y as i32);
    let ev = web_sys::MouseEvent::new_with_mouse_event_init_dict(name, &init).unwrap();
    target.dispatch_event(&ev).unwrap();
}

#[page_test]
fn a_rule_pasted_at_a_headings_start_goes_before_it() {
    let f = Fixture::new(r#"<h2 data-id="k">ab</h2>"#);
    f.focus("h2");
    f.handle.set_selection(Selection::cursor(Pos(1)));
    assert!(f.paste("X", "<hr><p>X</p>"));
    let k = Some("k".to_string());
    assert_eq!(
        f.blocks(),
        vec![
            ("hr".to_string(), String::new(), None),
            ("h2".to_string(), "Xab".to_string(), k),
        ],
        "the page's blocks"
    );
    f.teardown();
}

#[page_test]
fn paragraphs_pasted_in_a_headings_middle_leave_its_tail_a_heading() {
    let f = Fixture::new(r#"<h2 data-id="k">abcd</h2>"#);
    f.focus("h2");
    f.handle.set_selection(Selection::cursor(Pos(3)));
    assert!(f.paste("1\n2", "<p>1</p><p>2</p>"));
    let k = Some("k".to_string());
    assert_eq!(
        f.blocks(),
        vec![
            ("h2".to_string(), "ab1".to_string(), k.clone()),
            ("h2".to_string(), "2cd".to_string(), k),
        ],
        "the page's blocks"
    );
    f.teardown();
}

#[page_test]
fn a_kept_line_after_the_last_br_is_drawn() {
    // A positive control first: the space after the last `<br>` collapses.
    let one = Fixture::new("<p>a<br> </p>");
    assert_eq!(one.paragraph_lines(), 1.0, "<p>a<br> </p>");
    one.teardown();
    for html in [
        r#"<p style="white-space:pre-wrap !important">a<br> </p>"#,
        r#"<p style="white-space-collapse:preserve">a<br> </p>"#,
        "<p>a<br><wbr></p>",
        "<p>a<br><wbr> </p>",
    ] {
        let f = Fixture::new(html);
        assert_eq!(f.paragraph_lines(), 2.0, "{html}");
        f.teardown();
    }
}
