//! `rinch::font::inkless_chars` answers with the app's own faces and
//! defaults (#3148).
//!
//! The fixture face draws `x` as an EMPTY glyph
//! (`rinch-dom/assets/fonts/ink-test/make_fonts.py`), where every host font
//! (CI's DejaVu included) draws it with ink. So `x` is reported exactly when
//! the query reached the app's face, and not when it fell back to a host one.
//!
//! The first test goes through the process's registry, as an app does. No
//! other test registers this face, so that registry's faces are this test's
//! to read even with other tests running beside it; its defaults are not
//! (every `RinchApp` any test makes records its thread's), so the tests of
//! defaults and of the context's rebuild each use a [`FontRegistry`] of their
//! own.

use std::ops::Range;

use rinch_core::dom::{NodeHandle, RenderScope};

use super::{inkless_chars, inkless_chars_in};
use crate::app::RinchApp;
use crate::font::registry::{AppFontList, FontRegistry, PendingFont};
use crate::font::{AppFont, FontDefaults, GenericFamily};

const INK: &[u8] = include_bytes!("../../../../rinch-dom/assets/fonts/ink-test/RinchInkTest.ttf");

const STACK: &str = "'Rinch Ink Test'";

/// A family no host has: text in it is drawn in the defaults' standard font.
const MISSING: &str = "'Rinch Ink Test Nowhere 3148'";

const NONE: Vec<Range<usize>> = Vec::new();

fn app() -> RinchApp {
    RinchApp::new(|scope: &mut RenderScope| -> NodeHandle { scope.create_element("div") })
}

/// A registry of this test's own (an [`AppFontList`] holds a `'static` one).
fn registry() -> &'static FontRegistry {
    Box::leak(Box::new(FontRegistry::new()))
}

/// The fixture face as `register_app_font` keeps it.
fn ink_face() -> PendingFont {
    PendingFont {
        font: AppFont::new(INK),
        fill_empty_generics: false,
    }
}

/// Defaults whose standard font is the fixture face: `x` in [`MISSING`] is
/// reported under them, and drawn by a host face under Chrome's.
fn ink_standard() -> FontDefaults {
    FontDefaults::default().with_standard(STACK)
}

/// `f` on a thread of its own, which starts with Chrome's defaults.
fn on_a_fresh_thread<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| s.spawn(f).join().expect("the thread"))
}

/// An app made on a thread whose defaults are `defaults`.
fn app_with(registry: &'static FontRegistry, defaults: FontDefaults) -> AppFontList {
    on_a_fresh_thread(|| {
        rinch_dom::fonts::set_font_defaults(defaults);
        AppFontList::new_in(registry)
    })
}

#[test]
fn an_app_registered_face_is_honoured_on_any_thread_and_leaves_with_its_app() {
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
    let off_thread = on_a_fresh_thread(|| inkless_chars("Ax", STACK));
    assert_eq!(off_thread, vec![1..2], "off the UI thread");

    drop(app);
    assert_eq!(
        inkless_chars("Ax", STACK),
        NONE,
        "with its app gone the face is gone, and a host face draws `x`"
    );
}

/// The context is cached between calls; a face pushed into a live registry
/// after a call bumps its generation, and the next call builds the context
/// again with the face on it.
#[test]
fn a_face_pushed_after_a_query_rebuilds_the_context() {
    let registry = registry();
    let mut list = AppFontList::new_in(registry);
    assert_eq!(
        inkless_chars_in(registry, "Ax", STACK),
        NONE,
        "before the face: a host face draws `x`"
    );
    list.push(ink_face());
    assert_eq!(
        inkless_chars_in(registry, "Ax", STACK),
        vec![1..2],
        "after it: the face draws `x` empty"
    );
}

/// Off the thread the app was made on, the query lays text out under the
/// app's defaults, and the calling thread's own are back afterwards.
#[test]
fn off_the_ui_thread_the_apps_defaults_are_adopted_and_the_threads_restored() {
    let registry = registry();
    let mut list = app_with(registry, ink_standard());
    list.push(ink_face());
    let (before, got, after) = on_a_fresh_thread(|| {
        let before = rinch_dom::fonts::font_defaults();
        let got = inkless_chars_in(registry, "Ax", MISSING);
        (before, got, rinch_dom::fonts::font_defaults())
    });
    assert_ne!(
        before,
        ink_standard(),
        "the query thread's own defaults differ"
    );
    assert_eq!(got, vec![1..2], "the app's standard font drew the text");
    assert_eq!(after, before, "the thread's own defaults are back");
}

/// Two live apps with different defaults: the one made last answers, and
/// once it is dropped its defaults never answer again; the live app's do.
#[test]
fn a_dropped_apps_defaults_give_way_to_the_live_apps() {
    let registry = registry();
    let mut first = app_with(registry, ink_standard());
    first.push(ink_face());
    let second = app_with(registry, FontDefaults::default());
    let ask = || on_a_fresh_thread(|| inkless_chars_in(registry, "Ax", MISSING));
    assert_eq!(
        ask(),
        NONE,
        "the app made last answers: Chrome's standard font, a host face, draws `x`"
    );
    drop(second);
    assert_eq!(
        ask(),
        vec![1..2],
        "with it dropped, the live app's standard font (the fixture) answers"
    );
    drop(first);
    assert_eq!(ask(), NONE, "with no app live, the face is gone too");
}
