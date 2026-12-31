//! The flag on the ancestors of a box in a scroller.

use super::*;

fn scroll_page() -> String {
    format!(
        r#"<div data-m="cb" style="{CBS}position: relative"><div style="height: 20px"></div>
<div data-m="outer" style="{MID} overflow: auto; height: 100px;"><div style="width: 900px; height: 40px"></div>
<div data-m="inner" style="overflow: auto; width: 200px; height: 60px; margin-left: 11px"><div style="width: 700px; height: 400px"></div>
<div data-m="a" style="position: absolute; left: 5px; top: 6px; width: 20px; height: 20px"></div><div data-m="s" style="position: absolute; width: 20px; height: 20px"></div></div>
<div style="height: 300px"></div></div></div>
<div data-m="other" style="overflow: auto; width: 100px; height: 50px"><div style="height: 500px"></div></div>"#
    )
}

fn rel(doc: &RinchDocument, n: &str, to: &str) -> [f32; 2] {
    let r = rects(doc);
    [r[n][0] - r[to][0], r[n][1] - r[to][1]]
}

#[test]
fn d1_chain_flags_follow_structure() {
    let mut doc = build(&scroll_page());
    let (outer, inner, cb) = (m(&doc, "outer"), m(&doc, "inner"), m(&doc, "cb"));
    let a0 = rel(&doc, "a", "cb");
    let s0 = rel(&doc, "s", "cb");
    // a layout between scrolls (flags cleared and rebuilt)
    doc.set_scroll_top(inner, 23.0);
    doc.set_style(m(&doc, "other"), "height", "55px");
    frame(&mut doc);
    doc.set_scroll_left(inner, 31.0);
    doc.set_scroll_top(outer, 17.0);
    assert_eq!(rel(&doc, "a", "cb"), a0, "inset box after layout + scrolls");
    assert_eq!(
        rel(&doc, "s", "cb"),
        s0,
        "static box after layout + scrolls"
    );
    // the inner scroller becomes the containing block: its own scroll carries
    doc.set_style(inner, "position", "relative");
    frame(&mut doc);
    let ai = rel(&doc, "a", "inner");
    doc.set_scroll_top(inner, 40.0);
    assert_eq!(
        rel(&doc, "a", "inner"),
        [ai[0], ai[1] - 17.0],
        "own scroll carries"
    );
    // outer is no longer between a and its cb: scrolling it moves a with inner
    doc.set_scroll_top(outer, 30.0);
    assert_eq!(
        rel(&doc, "a", "inner"),
        [ai[0], ai[1] - 17.0],
        "outer scroll: box rides with inner"
    );
    // back to static: outer and inner between again, with NO scroll before layout
    doc.set_style(inner, "position", "static");
    frame(&mut doc);
    assert_eq!(rel(&doc, "a", "cb"), a0, "back under cb");
    doc.set_scroll_top(inner, 5.0);
    doc.set_scroll_left(outer, 9.0);
    assert_eq!(rel(&doc, "a", "cb"), a0, "scrolls after the flip back");
    assert_eq!(
        rel(&doc, "s", "cb"),
        s0,
        "static, scrolls after the flip back"
    );
    // cb is no scroll container, so a write to it moves nothing (#4001)
    doc.set_scroll_top(cb, 4.0);
    assert_eq!(rel(&doc, "a", "cb"), a0, "cb takes no scroll");
}

/// A scroll between a change that makes the scroller "between" and the layout
/// that change owes: flags are from the old layout.
#[test]
fn d2_scroll_before_the_owed_layout() {
    let mut doc = build(&scroll_page());
    let (outer, inner) = (m(&doc, "outer"), m(&doc, "inner"));
    doc.set_style(inner, "position", "relative");
    frame(&mut doc);
    // inner stops being the cb; scroll outer BEFORE the layout
    doc.set_style(inner, "position", "static");
    doc.set_scroll_top(outer, 21.0);
    doc.set_scroll_top(inner, 13.0);
    frame(&mut doc);
    let mut fresh = build(&scroll_page());
    let a0 = rel(&fresh, "a", "cb");
    let s0 = rel(&fresh, "s", "cb");
    let _ = &mut fresh;
    assert_eq!(rel(&doc, "a", "cb"), a0);
    assert_eq!(rel(&doc, "s", "cb"), s0);
}

/// A box moved INTO a scroller, no layout change otherwise... then scrolled
/// after the frame.
#[test]
fn d3_box_moved_into_and_out_of_a_scroller() {
    let mut doc = build(&scroll_page());
    let (outer, inner, cb) = (m(&doc, "outer"), m(&doc, "inner"), m(&doc, "cb"));
    let a = m(&doc, "a");
    doc.append_child(cb, a);
    frame(&mut doc);
    let a_direct = rel(&doc, "a", "cb");
    doc.set_scroll_top(outer, 12.0);
    doc.set_scroll_top(inner, 12.0);
    assert_eq!(
        rel(&doc, "a", "cb"),
        a_direct,
        "direct child: no scroller between"
    );
    doc.append_child(inner, a);
    frame(&mut doc);
    assert_eq!(rel(&doc, "a", "cb"), [5.0, 6.0]);
    doc.set_scroll_top(outer, 30.0);
    doc.set_scroll_top(inner, 44.0);
    assert_eq!(rel(&doc, "a", "cb"), [5.0, 6.0], "moved in, then scrolled");
}
