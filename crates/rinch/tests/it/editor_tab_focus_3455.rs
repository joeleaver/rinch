//! Tab onto a rich-text editor gives the editor the keyboard (#3455).
//!
//! An editor's container is a Tab stop when the app gives it a `tabindex` (and,
//! since #3470, with none while it is editable; the tests here give it one).
//! Tab focused it as a generic focusable node, so the editor never held the
//! keyboard: what was typed next went nowhere. A script's focus of the same
//! container (`focus()`, `EditorHandle::focus`) already took it as the editor.

use rinch::prelude::*;
use rinch::testing::TestApp;

/// `#one`, then an editor (`#ed`, `tabindex="0"`) holding "text".
fn mount() -> TestApp {
    TestApp::builder(|scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let one = scope.create_element("button");
        one.set_attribute("id", "one");
        one.set_attribute("style", "width: 100px; height: 30px;");
        root.append_child(&one);
        let handle = rinch::editor::create_editor();
        assert!(handle.load_html("<p>text</p>"));
        let ed = handle.mount(scope);
        ed.set_attribute("id", "ed");
        ed.set_attribute("tabindex", "0");
        ed.set_attribute("style", "width: 200px; height: 60px;");
        root.append_child(&ed);
        root
    })
    .size(800, 600)
    .mount()
}

fn focused_id(t: &TestApp) -> Option<String> {
    t.focused().and_then(|n| n.get_attribute("id"))
}

/// The positive control: a script's focus of the container gives the editor
/// the keyboard, and typing lands in it.
#[test]
fn a_script_focus_of_the_editor_takes_typing() {
    let mut t = mount();
    t.focus("#ed");
    t.type_text("Q");
    assert!(t.text("#ed").contains('Q'), "got {:?}", t.text("#ed"));
}

/// Tab from `#one` onto the editor, then typing: the text lands in the
/// editor, as in Chrome's Tab onto a `contenteditable`.
#[test]
fn tab_onto_an_editor_gives_it_the_keyboard() {
    let mut t = mount();
    t.click_on("#one");
    t.press_key("Tab");
    assert_eq!(
        focused_id(&t).as_deref(),
        Some("ed"),
        "Tab reached the editor"
    );
    t.type_text("Q");
    assert!(
        t.text("#ed").contains('Q'),
        "typing after Tab lands in the editor, got {:?}",
        t.text("#ed")
    );
}

/// Tab onto an editor below the fold of a scroller scrolls it into view, as
/// a Tab onto any other control does: the editor's claim asks for no scroll
/// of its own.
#[test]
fn tab_onto_an_editor_scrolls_it_into_view() {
    let mut t = TestApp::builder(|scope: &mut RenderScope| {
        let scroller = scope.create_element("div");
        scroller.set_attribute("id", "scroller");
        scroller.set_attribute("style", "height: 100px; overflow-y: auto;");
        let one = scope.create_element("button");
        one.set_attribute("id", "one");
        one.set_attribute("style", "width: 100px; height: 30px;");
        scroller.append_child(&one);
        let spacer = scope.create_element("div");
        spacer.set_attribute("style", "height: 400px;");
        scroller.append_child(&spacer);
        let handle = rinch::editor::create_editor();
        assert!(handle.load_html("<p>text</p>"));
        let ed = handle.mount(scope);
        ed.set_attribute("id", "ed");
        ed.set_attribute("tabindex", "0");
        ed.set_attribute("style", "width: 200px; height: 40px;");
        scroller.append_child(&ed);
        scroller
    })
    .size(800, 600)
    .mount();
    let bottom = |t: &TestApp| {
        let b = t.bounds("#scroller");
        b.y + b.height
    };
    assert!(
        t.bounds("#ed").y >= bottom(&t),
        "precondition: the editor starts below the fold"
    );
    t.click_on("#one");
    t.press_key("Tab");
    assert_eq!(
        focused_id(&t).as_deref(),
        Some("ed"),
        "Tab reached the editor"
    );
    let ed = t.bounds("#ed");
    assert!(
        ed.y + ed.height <= bottom(&t),
        "the editor was scrolled into view: {ed:?}, scroller bottom {}",
        bottom(&t)
    );
}
