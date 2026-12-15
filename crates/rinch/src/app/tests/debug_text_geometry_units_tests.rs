//! `get_caret_position` / `get_glyph_bounds` answer in **logical** px at
//! every scale factor (#421), like `absolute` and the input tools.
//!
//! Before #421 the two handlers took the node's box at scale 1.0 and the
//! offset inside it (paddings, the probe Parley layout's font size) at the
//! window's scale factor, so at scale 2 the answer was the box's logical
//! origin plus a doubled intra-box offset — and the probe layout paired a
//! doubled font with the logical `max_width`, wrapping at the wrong width.
//! Every fixture compares scale 2 against scale 1: at scale 1 the two units
//! coincide, which is the fixed point that hid the bug.

use super::*;
use std::cell::Cell;

/// `(input, textarea, paragraph)` node ids.
type Ids = Rc<Cell<Option<(u64, u64, u64)>>>;

/// An `<input>` and a `<textarea>` with off-zero paddings, placed off the
/// origin, and a `<p>` holding IFC text. Fonts and line heights are
/// declared; the textarea's text fits its 300px width at 14px but not at
/// 28px, so a probe layout built with a doubled font wraps it.
fn app_with_text_fields(ids: Ids) -> RinchApp {
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute(
            "style",
            "position: relative; width: 800px; height: 600px; \
             font-family: sans-serif; font-size: 14px; line-height: 20px",
        );
        let input = scope.create_element("input");
        input.set_attribute(
            "style",
            "position: absolute; left: 40px; top: 30px; width: 300px; height: 28px; \
             padding: 5px 0 0 13px; font-size: 14px; line-height: 20px",
        );
        input.set_attribute("value", "hello world");
        root.append_child(&input);

        let textarea = scope.create_element("textarea");
        textarea.set_attribute(
            "style",
            "position: absolute; left: 40px; top: 100px; width: 300px; height: 120px; \
             padding: 7px 0 0 11px; font-size: 14px; line-height: 20px",
        );
        textarea.set_attribute("value", "one two three four five six");
        root.append_child(&textarea);

        let p = scope.create_element("p");
        p.set_attribute(
            "style",
            "position: absolute; left: 40px; top: 300px; width: 300px; margin: 0; \
             font-size: 14px; line-height: 20px",
        );
        let text = scope.create_text("hello paragraph");
        p.append_child(&text);
        root.append_child(&p);

        ids.set(Some((
            input.node_id().0,
            textarea.node_id().0,
            p.node_id().0,
        )));
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    app
}

fn query(app: &mut RinchApp, kind: DebugCommandKind, scale: f64) -> serde_json::Value {
    let mut actions = Vec::new();
    let size = ((800.0 * scale) as u32, (600.0 * scale) as u32);
    match app.execute_debug_command(kind, &mut actions, scale, size) {
        DebugResult::Json { data } => data,
        other => panic!("expected JSON, got {other:?}"),
    }
}

fn caret(app: &mut RinchApp, node_id: u64, byte_offset: usize, scale: f64) -> (f64, f64) {
    let v = query(
        app,
        DebugCommandKind::GetCaretPosition {
            node_id,
            byte_offset,
        },
        scale,
    );
    (v["x"].as_f64().unwrap(), v["y"].as_f64().unwrap())
}

fn glyph(app: &mut RinchApp, node_id: u64, byte_offset: usize, scale: f64) -> [f64; 4] {
    let v = query(
        app,
        DebugCommandKind::GetGlyphBounds {
            node_id,
            byte_offset,
        },
        scale,
    );
    ["x", "y", "width", "height"].map(|k| v[k].as_f64().unwrap())
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

/// The top-left of the caret **painted** in field `input` with its caret
/// at byte `byte`, in logical px, read from the pixels of a scale-2 paint:
/// the field marked focused with its caret at `byte`, and the caret found as the dark ink in the column the engine's
/// caret rect names (only the caret is drawn there: its x is at a glyph
/// edge, and an empty field draws no glyph at all).
fn painted_caret_top_left(app: &mut RinchApp, input: u64, byte: usize) -> (f64, f64) {
    let (_, by, _, bh) = {
        let d = app.doc.as_ref().unwrap().borrow();
        crate::app::hit_testing::painted_element_box(&d.tree, input)
    };
    // The field unfocused first: no caret. Glyphs are drawn at their
    // quarter-pixel positions (#2286), so the last glyph's edge can reach
    // into the caret's column; ink this paint already has is not the caret.
    {
        let doc = app.doc.clone().unwrap();
        let mut d = doc.borrow_mut();
        let n = d.tree.nodes.get_mut(input).unwrap();
        n.erase_attribute("data-focused");
        d.tree.mark_paint_dirty(input);
    }
    app.resolve_and_repaint(800.0, 600.0);
    app.scene_dirty = true;
    app.has_previous_frame = false;
    let (without, _, _) = app.build_pixels(2.0, (1600, 1200), true);
    let dark = |p: &[u8; 4]| p[3] > 200 && p[0] < 100 && p[1] < 100 && p[2] < 100;
    let without: Vec<bool> = without.as_chunks::<4>().0.iter().map(dark).collect();
    // Focused with its caret at `byte`, as the runtime's caret sync
    // writes it (the attributes paint, the scroll and MCP all read).
    {
        let doc = app.doc.clone().unwrap();
        let mut d = doc.borrow_mut();
        let n = d.tree.nodes.get_mut(input).unwrap();
        n.write_attribute("data-focused", "true");
        n.write_attribute("data-cursor-pos", &byte.to_string());
        n.write_attribute("data-selection-start", &byte.to_string());
        d.tree.mark_paint_dirty(input);
    }
    app.resolve_and_repaint(800.0, 600.0);
    app.scene_dirty = true;
    app.has_previous_frame = false;
    // The column: the caret paint draws is 3 device px wide from its x.
    let rect = {
        let doc = app.doc.clone().unwrap();
        let mut d = doc.borrow_mut();
        let d = &mut *d;
        rinch_dom::form_control::painted_caret_rect(
            &d.tree,
            &mut d.font_cx,
            &mut d.layout_cx,
            input,
            byte,
            rinch_core::dom::CaretAffinity::Downstream,
        )
        .unwrap()
    };
    let (px, w, _) = app.build_pixels(2.0, (1600, 1200), true);
    let w = w as usize;
    let (cx0, cx1) = (
        ((rect.0 - 1.0) * 2.0) as usize,
        ((rect.0 + 3.0) * 2.0) as usize,
    );
    let (mut left, mut top) = (usize::MAX, usize::MAX);
    for (i, p) in px.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i % w, i / w);
        let inside = x >= cx0
            && x < cx1
            && (y as f32) > (by + 2.5) * 2.0
            && (y as f32) < (by + bh - 2.5) * 2.0;
        if inside && dark(p) && !without[i] {
            left = left.min(x);
            top = top.min(y);
        }
    }
    assert!(left != usize::MAX, "positive control: a caret is painted");
    (left as f64 / 2.0, top as f64 / 2.0)
}

/// MCP `get_caret_position` answers the caret paint draws, at scale 2
/// (#1721): pixel oracle for the two fixtures above, at byte 0 and at the
/// end of a value.
#[test]
fn painted_caret_matches_mcp_at_scale_two() {
    let ids: Ids = Rc::default();
    let mut app = app_with_text_fields(ids.clone());
    let (input, _, _) = ids.get().unwrap();
    for byte in [0, 11] {
        let painted = painted_caret_top_left(&mut app, input, byte);
        let mcp = caret(&mut app, input, byte, 2.0);
        assert!(
            (mcp.0 - painted.0).abs() <= 0.5 && (mcp.1 - painted.1).abs() <= 0.5,
            "byte {byte}: MCP {mcp:?} vs painted {painted:?}"
        );
    }
    // And emptied: the early-return branch, the caret at the column start.
    {
        let doc = app.doc.clone().unwrap();
        doc.borrow_mut()
            .set_attribute(rinch_core::dom::NodeId(input), "value", "");
    }
    app.resolve_and_repaint(800.0, 600.0);
    let painted = painted_caret_top_left(&mut app, input, 0);
    let mcp = caret(&mut app, input, 0, 2.0);
    assert!(
        (mcp.0 - painted.0).abs() <= 0.5 && (mcp.1 - painted.1).abs() <= 0.5,
        "empty: MCP {mcp:?} vs painted {painted:?}"
    );
}

/// The input's caret at scale 2 is where it is at scale 1, and at byte 0
/// it is the box's logical origin plus its logical paddings.
#[test]
fn an_input_caret_is_logical_at_scale_two() {
    let ids: Ids = Rc::default();
    let mut app = app_with_text_fields(ids.clone());
    let (input, _, _) = ids.get().unwrap();

    // Byte 0 is where paint draws the caret (#1721): x at the content
    // box — the UA input's 2px border plus the 13px padding — and y where
    // paint centres the line in the 28px box, not at the top padding.
    // `painted_caret_matches_mcp_at_scale_two` checks this against the
    // painted pixels.
    let (x0, y0) = caret(&mut app, input, 0, 1.0);
    let painted = painted_caret_top_left(&mut app, input, 0);
    assert!(
        close(x0, 40.0 + 2.0 + 13.0) && (y0 - painted.1).abs() < 0.5,
        "byte 0 sits at the painted caret, x 55 (border + padding) and y {}, got ({x0}, {y0})",
        painted.1
    );
    for byte in [0, 5, 11] {
        let one = caret(&mut app, input, byte, 1.0);
        let two = caret(&mut app, input, byte, 2.0);
        assert!(
            close(one.0, two.0) && close(one.1, two.1),
            "byte {byte}: scale 2 must answer the scale-1 (logical) caret {one:?}, got {two:?}"
        );
    }
}

/// The same for an input's glyph box, width and height included.
#[test]
fn an_input_glyph_box_is_logical_at_scale_two() {
    let ids: Ids = Rc::default();
    let mut app = app_with_text_fields(ids.clone());
    let (input, _, _) = ids.get().unwrap();
    for byte in [0, 6] {
        let one = glyph(&mut app, input, byte, 1.0);
        let two = glyph(&mut app, input, byte, 2.0);
        assert!(
            one.iter().zip(two).all(|(a, b)| close(*a, b)),
            "byte {byte}: scale 2 must answer the scale-1 (logical) box {one:?}, got {two:?}"
        );
    }
}

/// A textarea's probe layout wraps at the logical width: its last caret
/// stays on the first line at scale 2, where a doubled font wrapped it.
#[test]
fn a_textarea_caret_wraps_at_the_logical_width_at_scale_two() {
    let ids: Ids = Rc::default();
    let mut app = app_with_text_fields(ids.clone());
    let (_, textarea, _) = ids.get().unwrap();
    let end = "one two three four five six".len();
    let one = caret(&mut app, textarea, end, 1.0);
    let two = caret(&mut app, textarea, end, 2.0);
    // One line, at the content box's top (#827): the textarea's top 100,
    // the UA textarea's 1px border, then its 7px top padding — Chrome's
    // text origin. Before #827 the column started at the padding alone.
    // The caret stands over the glyphs (#320, as Chrome), so it is the
    // line's half-leading below that line top: under 3px for 14px text
    // on a 20px line, and the same as the caret at the line's start. A
    // second line would put it 20px lower.
    let start = caret(&mut app, textarea, 0, 1.0);
    let line_top = 100.0 + 1.0 + 7.0;
    assert!(
        close(one.1, start.1) && one.1 > line_top && one.1 < line_top + 3.0,
        "at scale 1 the text fits one line, got {one:?} (line start {start:?})"
    );
    assert!(
        close(one.0, two.0) && close(one.1, two.1),
        "scale 2 must answer the scale-1 (logical) caret {one:?}, got {two:?}"
    );
}

/// An `<input>` with an empty value takes its own early return (its
/// caret is the content origin, no layout built), with its own paddings:
/// logical at scale 2 too. From the PR #1133 review, which found this
/// branch unpinned by the fixtures above.
#[test]
fn an_empty_input_caret_is_logical_at_scale_two() {
    let id: Rc<Cell<u64>> = Rc::default();
    let id2 = id.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute(
            "style",
            "width: 800px; height: 600px; font-family: sans-serif; \
             font-size: 14px; line-height: 20px",
        );
        let input = scope.create_element("input");
        input.set_attribute(
            "style",
            "position: absolute; left: 40px; top: 30px; width: 300px; height: 20px; \
             padding: 3px 0 0 13px; font-size: 14px; line-height: 20px; \
             box-sizing: border-box",
        );
        input.set_attribute("value", "");
        root.append_child(&input);
        id2.set(input.node_id().0);
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let input = id.get();

    // Where paint draws the empty field's caret (#1721): x at the content
    // box (the UA 2px border plus the 13px padding), y with the line
    // centred in the 20px box as paint centres it, not at the top padding
    // (33). The empty case is checked against the pixels in the taller
    // field of `painted_caret_matches_mcp_at_scale_two`; this 20px one is
    // shorter than its line (a border box, its padding and border inside
    // the 20px: a text input is `content-box` by default, #1278), so its
    // caret runs over the border.
    let one = caret(&mut app, input, 0, 1.0);
    assert!(
        close(one.0, 40.0 + 2.0 + 13.0) && one.1 > 30.0 && one.1 < 33.0,
        "the empty input's caret: x 55 (border + padding), y centred above the 33 top padding, got {one:?}"
    );
    let two = caret(&mut app, input, 0, 2.0);
    assert!(
        close(one.0, two.0) && close(one.1, two.1),
        "scale 2 must answer the scale-1 (logical) caret {one:?}, got {two:?}"
    );
}

/// IFC text was already logical; pinned so it stays that way.
#[test]
fn a_paragraph_caret_and_glyph_are_the_same_at_both_scales() {
    let ids: Ids = Rc::default();
    let mut app = app_with_text_fields(ids.clone());
    let (_, _, p) = ids.get().unwrap();
    assert_eq!(caret(&mut app, p, 6, 1.0), caret(&mut app, p, 6, 2.0));
    assert_eq!(glyph(&mut app, p, 6, 1.0), glyph(&mut app, p, 6, 2.0));
    let (x, y) = caret(&mut app, p, 0, 1.0);
    assert!(close(x, 40.0) && close(y, 300.0), "got ({x}, {y})");
}
