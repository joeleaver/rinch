//! Home, End, clicks and vertical moves where a line wraps inside a word.

use super::*;

/// Which measured line (index into `starts`) the caret's rect falls on, by its
/// vertical middle.
fn caret_line(f: &Fixture, starts: &[u32]) -> Option<usize> {
    let r = f.handle.caret_rect(f.handle.selection().head())?;
    let y = r.y as f64 + r.height as f64 / 2.0;
    starts.iter().position(|&s| {
        let c = f.char_rect(s);
        y >= c.top() && y <= c.bottom()
    })
}

/// A long word broken by `overflow-wrap`: a GLYPH wrap, with no hanging space.
/// The caret goes on line 2 of at least four. `(f, starts, caret)`.
fn glyph_wrapped() -> (Fixture, Vec<u32>, u32) {
    let f = Fixture::mounted(LONG_WORD, "overflow-wrap: anywhere;");
    let starts = f.line_starts();
    assert!(
        starts.len() >= 4,
        "positive control: the word breaks over 4+ lines, {starts:?}"
    );
    f.focus();
    let caret = starts[1] + 3;
    f.caret_at(caret);
    (f, starts, caret)
}

/// Caret affinity (#301, PR #1019): End on a glyph wrap lands AT the wrap point
/// — the same model position as the next line's start — and draws at the end of
/// the line it was pressed on (upstream). Home from there goes back to that
/// line's start; a second End stays.
#[page_test]
fn end_on_a_glyph_wrap_lands_at_the_wrap_upstream() {
    let (f, starts, _) = glyph_wrapped();
    assert!(f.key("End", false));
    assert_eq!(f.head(), starts[2], "End lands on the wrap point itself");
    assert_eq!(
        caret_line(&f, &starts),
        Some(1),
        "drawn on the line End was pressed on"
    );
    assert!(f.key("End", false));
    assert_eq!(f.head(), starts[2], "a second End stays");
    assert_eq!(caret_line(&f, &starts), Some(1));
    assert!(f.key("Home", false));
    assert_eq!(
        f.head(),
        starts[1],
        "End, Home comes back to the line's start"
    );
    assert_eq!(caret_line(&f, &starts), Some(1));
    f.teardown();
}

/// Home on a glyph wrap: the line's start is the previous line's wrap point, and
/// the caret draws at the start of the line Home was pressed on (downstream); a
/// second Home stays, and End reaches the same line's end.
#[page_test]
fn home_on_a_glyph_wrap_draws_on_its_own_line() {
    let (f, starts, caret) = glyph_wrapped();
    assert!(f.key("Home", false));
    assert_eq!(f.head(), starts[1]);
    assert_eq!(
        caret_line(&f, &starts),
        Some(1),
        "drawn on the line Home was pressed on"
    );
    assert!(f.key("Home", false));
    assert_eq!(f.head(), starts[1], "a second Home stays");
    assert!(f.key("End", false));
    assert_eq!(f.head(), starts[2], "Home, End reaches the same line's end");
    f.caret_at(caret);
    assert!(f.key("Home", true));
    assert!(f.key("End", true));
    assert_eq!(
        f.handle.selection(),
        Selection::text(Pos(caret as usize + 1), Pos(starts[2] as usize + 1)),
        "Shift+Home, Shift+End selects from the caret to the line's end"
    );
    f.teardown();
}

/// Typing after End on a glyph wrap inserts at the end of the upper line — at
/// the wrap point, not one character short of it.
#[page_test]
fn typing_after_end_on_a_glyph_wrap_appends_to_the_upper_line() {
    let (f, starts, _) = glyph_wrapped();
    assert!(f.key("End", false));
    assert!(f.before_input_text("X"));
    let n = count(LONG_WORD);
    assert_eq!(
        f.text(),
        format!(
            "{}X{}",
            slice(LONG_WORD, 0, starts[2]),
            slice(LONG_WORD, starts[2], n)
        )
    );
    f.teardown();
}

/// The hint belongs to the selection it was set with: any other selection write
/// clears it — here an app's `set_selection` of the very same caret, which draws
/// downstream, at the start of the next line.
#[page_test]
fn an_app_set_selection_clears_the_hint() {
    let (f, starts, _) = glyph_wrapped();
    assert!(f.key("End", false));
    assert_eq!(
        caret_line(&f, &starts),
        Some(1),
        "control: End draws upstream"
    );
    f.handle
        .set_selection(Selection::cursor(Pos(starts[2] as usize + 1)));
    assert_eq!(
        caret_line(&f, &starts),
        Some(2),
        "the plain caret draws downstream"
    );
    f.teardown();
}

/// A click past the end of a wrapped line lands on its wrap point and draws on
/// the clicked line (upstream); a click on the next line's first character lands
/// on the same position and draws there (downstream).
#[page_test]
fn a_click_past_a_wrapped_lines_end_draws_on_the_clicked_line() {
    let f = Fixture::mounted(TEXT, "");
    let starts = f.line_starts();
    assert!(starts.len() >= 4, "{starts:?}");
    f.focus();
    // Line 2 (index 1) ends in a hanging space: click right of its last glyph,
    // inside the paragraph.
    let last = f.char_rect(starts[2] - 2);
    let p = f.para().get_bounding_client_rect();
    let x = ((last.right() + p.right()) / 2.0) as f32;
    let y = (last.top() + last.height() / 2.0) as f32;
    assert!(
        x as f64 > last.right() + 2.0,
        "positive control: the line is ragged, so there is room past its end"
    );
    mouse("mousedown", x, y);
    mouse("mouseup", x, y);
    assert_eq!(f.head(), starts[2], "the click lands on the wrap point");
    assert_eq!(
        caret_line(&f, &starts),
        Some(1),
        "and draws on the clicked line"
    );
    let c = f.char_rect(starts[2]);
    let (x, y) = ((c.left() + 1.0) as f32, (c.top() + c.height() / 2.0) as f32);
    mouse("mousedown", x, y);
    mouse("mouseup", x, y);
    assert_eq!(f.head(), starts[2]);
    assert_eq!(
        caret_line(&f, &starts),
        Some(2),
        "a click at the next line's start draws there"
    );
    f.teardown();
}

/// A vertical move whose goal column lies past the target line's end lands on
/// its wrap point and draws on the target line (upstream) — Chrome 153 native:
/// End then ArrowDown lands on the next wrap point, ArrowUp back on this one.
/// (From the second review of PR #1019.)
#[page_test]
fn a_vertical_move_onto_a_wrap_point_draws_on_the_target_line() {
    vertical_move_onto_a_wrap_point(None);
}

/// The same with a line box 1.75 caret heights tall — measured on this host's
/// face, so it holds on any — which puts the point a vertical move probes on
/// the target line (1.5 caret heights below the caret's top) in that line's
/// leading, ABOVE its glyphs and outside both of the wrap point's caret rects:
/// which side of the wrap the hit belongs to must be decided by nearness, not
/// containment. With the editor's own 1.65 line height it depended on the
/// font: CI's face (a 17px caret in a 26.4px line) put the probe 0.9px above
/// the caret rect and drew the caret a line low, where this host's did not.
#[page_test]
fn a_vertical_move_onto_a_wrap_point_with_leading_above_the_glyphs() {
    let f = Fixture::mounted(LONG_WORD, "overflow-wrap: anywhere;");
    let caret = f.handle.caret_rect(Pos(2)).expect("a caret").height;
    f.teardown();
    assert!(caret > 8.0, "positive control: a caret height, {caret}");
    vertical_move_onto_a_wrap_point(Some(&format!("line-height: {}px", caret * 1.75)));
}

fn vertical_move_onto_a_wrap_point(p_style: Option<&str>) {
    remove_test_sheets();
    let sheet = p_style.map(|decl| {
        let sheet = document().create_element("style").unwrap();
        // Not `HOST_MARKER`: mounting sweeps those away.
        sheet
            .set_attribute("data-test-sheet-soft-line", "")
            .unwrap();
        sheet.set_text_content(Some(&format!(
            "[data-test-host-soft-line] [data-pm-editor] p {{ {decl} }}"
        )));
        document().head().unwrap().append_child(&sheet).unwrap();
        sheet
    });
    let f = Fixture::mounted(LONG_WORD, "overflow-wrap: anywhere;");
    let starts = f.line_starts();
    assert!(starts.len() >= 5, "{starts:?}");
    f.focus();
    f.caret_at(starts[1] + 3);
    assert!(f.key("End", false));
    assert_eq!(f.head(), starts[2]);
    let before = f.handle.caret_rect(f.handle.selection().head());
    assert!(f.key("ArrowDown", false));
    assert_eq!(f.head(), starts[3], "down onto line 3's wrap point");
    let geometry = || {
        let s3 = Pos(starts[3] as usize + 1);
        let r = |a| f.handle.caret_rect_with_affinity(s3, a);
        format!(
            "starts {starts:?}; End caret {before:?}; affinity {:?}; at the wrap: up {:?} \
             down {:?}; char before ({}, {}, {}), char after ({}, {}, {})",
            f.handle.caret_affinity(),
            r(rinch_web::CaretAffinity::Upstream),
            r(rinch_web::CaretAffinity::Downstream),
            f.char_rect(starts[3] - 1).left(),
            f.char_rect(starts[3] - 1).top(),
            f.char_rect(starts[3] - 1).right(),
            f.char_rect(starts[3]).left(),
            f.char_rect(starts[3]).top(),
            f.char_rect(starts[3]).right(),
        )
    };
    assert_eq!(
        caret_line(&f, &starts),
        Some(2),
        "drawn on line 3, not 4: {}",
        geometry()
    );
    assert!(f.key("ArrowUp", false));
    assert_eq!(f.head(), starts[2]);
    assert_eq!(caret_line(&f, &starts), Some(1), "back up, drawn on line 2");
    f.teardown();
    if let Some(sheet) = sheet {
        sheet.remove();
    }
}

/// A downstream caret at a wrap point in a right-to-left paragraph is drawn at
/// the start edge of the lower line — its RIGHT edge.
#[page_test]
fn a_downstream_caret_at_an_rtl_wrap_draws_at_the_right_edge() {
    let f = Fixture::mounted(HEBREW, "direction: rtl;");
    let starts = f.line_starts();
    assert!(starts.len() >= 3, "{starts:?}");
    f.focus();
    f.caret_at(starts[1]);
    let r = f
        .handle
        .caret_rect(f.handle.selection().head())
        .expect("a caret");
    let c = f.char_rect(starts[1]);
    assert!(
        (r.x as f64 - c.right()).abs() <= 1.0,
        "caret x {} at the right edge {} of the line's first char (left {})",
        r.x,
        c.right(),
        c.left()
    );
    assert_eq!(caret_line(&f, &starts), Some(1));
    f.teardown();
}

/// A press on the right half of the last letter of a glyph-wrapped line lands
/// after it — on the wrap point, drawn on that line.
#[page_test]
fn a_press_on_the_right_half_of_a_glyph_wraps_last_letter_lands_after_it() {
    let f = Fixture::mounted(LONG_WORD, "overflow-wrap: anywhere;");
    let starts = f.line_starts();
    assert!(starts.len() >= 4, "{starts:?}");
    f.focus();
    let last = f.char_rect(starts[2] - 1);
    let x = (last.left() + last.width() * 0.6) as f32;
    let y = (last.top() + last.height() / 2.0) as f32;
    mouse("mousedown", x, y);
    mouse("mouseup", x, y);
    assert_eq!(f.head(), starts[2], "after the last letter, not before it");
    assert_eq!(caret_line(&f, &starts), Some(1));
    f.teardown();
}

/// A caret right before a hard break (`<br>`) is drawn at the end of its own
/// line — where Chrome draws the DOM point at the end of that text — and the
/// caret right after it at the start of the next. The view gives a hard break no
/// bytes, so both positions share one byte offset; the downstream draw used to
/// step past the `<br>` and put the first on the next line too (PR #1019's third
/// review).
#[page_test]
fn a_caret_before_a_hard_break_draws_on_its_own_line() {
    let f = Fixture::mounted("alpha bravo<br>charlie delta", "width: 400px;");
    f.focus();
    let text = f.para().first_child().unwrap();
    assert_eq!(
        text.text_content().unwrap(),
        "alpha bravo",
        "positive control"
    );
    let range = document().create_range().unwrap();
    range.set_start(&text, 11).unwrap();
    range.set_end(&text, 11).unwrap();
    let chrome = range.get_bounding_client_rect();
    // "alpha bravo" is 1..12; the break 12..13; "charlie" from 13.
    for (what, set) in [("caret_rect", false), ("the caret itself", true)] {
        if set {
            f.handle.set_selection(Selection::cursor(Pos(12)));
        }
        let r = f.handle.caret_rect(Pos(12)).expect("a rect");
        assert!(
            (r.y as f64 - chrome.y()).abs() < 1.0 && (r.x as f64 - chrome.x()).abs() < 1.0,
            "{what}: before the break at ({}, {}), Chrome ({}, {})",
            r.x,
            r.y,
            chrome.x(),
            chrome.y()
        );
    }
    let after = f.handle.caret_rect(Pos(13)).expect("a rect");
    let c = f.char_rect_in(f.para().last_child().unwrap(), 0);
    assert!(
        (after.y as f64 - c.top()).abs() < 1.0 && (after.x as f64 - c.left()).abs() < 1.0,
        "after the break: ({}, {}) vs the next line's first char ({}, {})",
        after.x,
        after.y,
        c.left(),
        c.top()
    );
    f.teardown();
}

/// The affinity-blind caret query answers DOWNSTREAM at a soft wrap on the web,
/// as on desktop: the start of the lower line, not the collapsed range Chrome
/// draws at the upper line's end (`NodeHandle::query_caret_position`, the
/// public door to `DomLayout::query_caret_position`).
#[page_test]
fn the_blind_caret_query_answers_downstream_at_a_wrap() {
    let slot: std::rc::Rc<std::cell::RefCell<Option<rinch_core::dom::NodeHandle>>> =
        Default::default();
    let f = Fixture::mounted_capturing(LONG_WORD, "overflow-wrap: anywhere;", slot.clone());
    let starts = f.line_starts();
    assert!(starts.len() >= 3, "{starts:?}");
    let block = f.handle.caret_address(Pos(1)).unwrap().0;
    let container = slot.borrow().clone().expect("the container");
    let para = container
        .children()
        .into_iter()
        .find(|c| c.node_id().0 == block)
        .expect("the paragraph's handle");
    let byte = starts[1] as usize; // ASCII: bytes are chars
    let next = f.char_rect(starts[1]);
    let p = f.para().get_bounding_client_rect();
    let (lx, ly) = para.query_caret_position(byte).expect("a position");
    assert!(
        (ly as f64 - (next.top() - p.top())).abs() < 1.0
            && (lx as f64 - (next.left() - p.left())).abs() < 1.0,
        "at the wrap ({lx}, {ly}) vs the lower line's start ({}, {})",
        next.left() - p.left(),
        next.top() - p.top()
    );
    f.teardown();
}
