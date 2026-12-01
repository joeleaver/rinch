//! The line edges of a line that is scrolled out of view.

use super::*;

// ── #1026: a caret line scrolled out of view ────────────────────────────────

/// Scroll `f`'s host (an `overflow: auto` scroller) so the caret's line —
/// line 2 — sits far above its visible box, and prove it is clipped: the probe
/// point at the line's middle is outside the scroller, so a hit test there
/// cannot answer the paragraph.
fn scroll_line_away_in_host(f: &Fixture, caret: u32) {
    f.host.set_scroll_top(300);
    let host = f.host.get_bounding_client_rect();
    let line = f.char_rect(caret);
    assert!(
        // Asked for 300. How far the host scrolls depends on the browser window,
        // not the engine: 231 in Firefox 157 under geckodriver and in Chromium's
        // headless shell at 1000x800, 300 in Chrome under chromedriver and in
        // either at 1000x3000. The line is clipped above the host at all of them.
        f.host.scroll_top() >= 200 && line.bottom() < host.top(),
        "positive control: the caret's line ({}..{}) is scrolled above the host ({}), scrollTop {} of {}",
        line.top(),
        line.bottom(),
        host.top(),
        f.host.scroll_top(),
        f.host.scroll_height()
    );
}

/// A scroller whose content is much taller than its box: the paragraph wraps
/// as in [`middle_line`], and a tall bottom padding gives it room to scroll.
const SCROLLER: &str = "height: 40px; overflow: auto; padding-bottom: 600px;";

/// Home and End on a caret whose line is scrolled out of an `overflow: auto`
/// editor host still go to that visual line's edges — Chrome's own Home/End
/// work on an off-screen caret. They used to fall back to the textblock's edges
/// (#1026), because the line was found by hit-testing points on it.
#[page_test]
fn home_and_end_on_a_line_scrolled_out_of_the_host() {
    let (f, start, caret, next) = middle_line(TEXT, SCROLLER);
    // Asked before the focus: the oracle's selection takes it.
    let chrome = f.chrome_line_boundary(caret, true);
    f.focus();
    scroll_line_away_in_host(&f, caret);
    f.caret_at(caret);
    assert!(f.key("End", false));
    assert_eq!(
        f.head(),
        chrome,
        "End: Chrome's line boundary, not {next}.."
    );
    f.caret_at(caret);
    assert!(f.key("Home", false));
    assert_eq!(f.head(), start, "Home: the visual line's start");
    f.teardown();
}

/// The soft-line deletes on a caret line scrolled out of the host take that
/// line's prefix and rest, not the whole block's.
#[page_test]
fn soft_line_deletes_on_a_line_scrolled_out_of_the_host() {
    let (f, start, caret, _) = middle_line(TEXT, SCROLLER);
    let chrome_end = f.chrome_line_boundary(caret, true);
    f.focus();
    scroll_line_away_in_host(&f, caret);
    f.caret_at(caret);
    assert!(f.before_input("deleteSoftLineForward"));
    assert_eq!(
        f.text(),
        format!(
            "{}{}",
            slice(TEXT, 0, caret),
            slice(TEXT, chrome_end, count(TEXT))
        )
    );
    f.teardown();

    let (f, start2, caret2, _) = middle_line(TEXT, SCROLLER);
    assert_eq!((start2, caret2), (start, caret));
    f.focus();
    scroll_line_away_in_host(&f, caret);
    f.caret_at(caret);
    assert!(f.before_input("deleteSoftLineBackward"));
    assert_eq!(
        f.text(),
        format!(
            "{}{}",
            slice(TEXT, 0, start),
            slice(TEXT, caret, count(TEXT))
        )
    );
    f.teardown();
}

/// The same off the page's viewport: the caret's line scrolled above the top of
/// the window, where `caretRangeFromPoint` answers nothing at all.
#[page_test]
fn home_and_end_on_a_line_scrolled_off_the_page() {
    let (f, start, caret, _) = middle_line(TEXT, "margin-bottom: 4000px;");
    let chrome = f.chrome_line_boundary(caret, true);
    f.focus();
    let win = web_sys::window().unwrap();
    let line = f.char_rect(caret);
    win.scroll_by_with_x_and_y(0.0, line.bottom() + 500.0);
    let line = f.char_rect(caret);
    assert!(
        line.bottom() < 0.0,
        "positive control: the caret's line is above the viewport ({})",
        line.bottom()
    );
    f.caret_at(caret);
    assert!(f.key("End", false));
    assert_eq!(f.head(), chrome, "End");
    f.caret_at(caret);
    assert!(f.key("Home", false));
    assert_eq!(f.head(), start, "Home");
    win.scroll_to_with_x_and_y(0.0, 0.0);
    f.teardown();
}
