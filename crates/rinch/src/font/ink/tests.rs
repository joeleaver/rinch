//! `rinch::font::inkless_chars` answers with the app's own faces (#3148).
//!
//! The fixture face draws `x` as an EMPTY glyph
//! (`rinch-dom/assets/fonts/ink-test/make_fonts.py`), where every host font
//! (CI's DejaVu included) draws it with ink. So `x` is reported exactly when
//! the query reached the app's face, and not when it fell back to a host one.
//! No other test registers this face, so the process-wide list is this
//! test's to read even with other tests running beside it.

use std::ops::Range;

use rinch_core::dom::{NodeHandle, RenderScope};

use super::inkless_chars;
use crate::app::RinchApp;
use crate::font::{AppFont, GenericFamily};

const INK: &[u8] = include_bytes!("../../../../rinch-dom/assets/fonts/ink-test/RinchInkTest.ttf");

const STACK: &str = "'Rinch Ink Test'";

fn app() -> RinchApp {
    RinchApp::new(|scope: &mut RenderScope| -> NodeHandle { scope.create_element("div") })
}

#[test]
fn an_app_registered_face_is_honoured_on_any_thread_and_leaves_with_its_app() {
    let none: Vec<Range<usize>> = Vec::new();
    // Claimed for `fantasy` too, so the generic slot claim goes the
    // documents' way as well.
    const FANTASY: &[GenericFamily] = &[GenericFamily::Fantasy];

    let mut app = app();
    app.register_app_font(AppFont::new(INK).with_generics(FANTASY));

    assert_eq!(inkless_chars("Ax", STACK), vec![1..2], "by family name");
    assert_eq!(
        inkless_chars("Ax", "fantasy"),
        vec![1..2],
        "by its claimed generic"
    );
    let off_thread = std::thread::spawn(|| inkless_chars("Ax", STACK))
        .join()
        .expect("the query thread");
    assert_eq!(off_thread, vec![1..2], "off the UI thread");

    drop(app);
    assert_eq!(
        inkless_chars("Ax", STACK),
        none,
        "with its app gone the face is gone, and a host face draws `x`"
    );
}
