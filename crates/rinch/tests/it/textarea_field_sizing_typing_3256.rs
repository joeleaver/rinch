//! A `field-sizing: content` textarea grows while it is typed into, with
//! focus staying put (#3256), through `TestApp`'s own key path.
//!
//! Before the fix a real window kept the box one row tall until a focus
//! change restyled it: the shell writes the focused field's `value` around
//! `set_attribute`, so the re-measure queue never heard of the edit, and a
//! controlled field's `value` echo wrote the same text, a no-op. The shell's
//! own frame-by-frame proof is `app::tests::textarea_autosize_3203_tests`.

use rinch::prelude::*;
use rinch::testing::TestApp;

/// Long enough to wrap several times in a 240px box, with no newline.
const DRAFT: &str = "A paragraph typed with no newline, long enough to wrap many times \
                     in a narrow box, as a person writes a message to a friend.";

const STYLE: &str = "display: block; width: 240px; field-sizing: content; \
                     font-size: 14px; line-height: 20px; padding: 2px 0 6px; \
                     border: 0; max-height: 400px";

fn height(app: &TestApp) -> f32 {
    app.bounds("#field").height
}

/// Each typed line grows the box, as in Chrome; Backspace shrinks it.
#[test]
fn typing_grows_a_controlled_content_sized_textarea() {
    let mut app = TestApp::mount(|__scope: &mut RenderScope| {
        let value = Signal::new(String::new());
        rsx! {
            textarea {
                id: "field",
                style: STYLE,
                value: {|| value.get()},
                oninput: move |v: String| value.set(v),
            }
        }
    });
    let one_row = height(&app);
    assert_eq!(one_row, 28.0, "one 20px line and 8px of padding");

    app.click_on("#field");
    app.type_text(DRAFT);
    let grown = height(&app);
    assert!(
        grown >= one_row + 3.0 * 20.0,
        "four or more lines, still focused: {grown}"
    );
    assert_eq!((grown - 8.0) % 20.0, 0.0, "whole lines: {grown}");

    for _ in 0..DRAFT.chars().count() {
        app.press_key("Backspace");
    }
    assert_eq!(height(&app), one_row, "empty again: one row");
}

/// The same with no app state behind the value.
#[test]
fn typing_grows_an_uncontrolled_content_sized_textarea() {
    let mut app = TestApp::mount(|__scope: &mut RenderScope| {
        rsx! { textarea { id: "field", style: STYLE } }
    });
    let one_row = height(&app);
    app.click_on("#field");
    app.type_text(DRAFT);
    assert!(
        height(&app) >= one_row + 3.0 * 20.0,
        "grew while focused: {}",
        height(&app)
    );
}
