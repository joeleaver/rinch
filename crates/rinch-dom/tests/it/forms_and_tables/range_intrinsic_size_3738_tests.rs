//! An `<input type=range>` has an intrinsic size (#3738): a 129x16 content
//! box with a 2px margin, as in Chrome 159. It was 0x0, so an unsized range
//! could be neither seen nor pressed.
//!
//! Every number is Chrome 159's for the same markup (Playwright driving real
//! Chrome on Linux, standards mode, no author rule but the ones written
//! here). The size depends on no font, so nothing here waits on one.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

fn el(doc: &mut RinchDocument, parent: NodeId, tag: &str, style: &str) -> NodeId {
    let e = doc.create_element(tag);
    doc.set_attribute(e, "style", style);
    doc.append_child(parent, e);
    e
}

fn range(doc: &mut RinchDocument, parent: NodeId, style: &str) -> NodeId {
    let r = el(doc, parent, "input", style);
    doc.set_attribute(r, "type", "range");
    r
}

/// `(x, y, width, height)`, `x`/`y` from the parent's border box.
fn rect(doc: &RinchDocument, id: NodeId) -> (f32, f32, f32, f32) {
    let l = &doc.tree.get(id.0).unwrap().layout;
    (l.x, l.y, l.width, l.height)
}

fn size(doc: &RinchDocument, id: NodeId) -> (f32, f32) {
    let (_, _, w, h) = rect(doc, id);
    (w, h)
}

/// Chrome 159: an unsized range is 129x16 with a 2px margin on every side,
/// inline (the UA `inline-block`) and `display: block` alike. A block range
/// is not stretched to its container (300px here): it keeps its track, as
/// a text field keeps its `size` (#1195), and its margins make a 20px
/// `flow-root` around it. rinch gave 0x0 and no margin.
#[test]
fn an_unsized_range_is_129_by_16_with_a_2px_margin() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let c = el(&mut doc, body, "div", "width: 300px");
    let inline = range(&mut doc, c, "");
    // A `flow-root`, so the range's margins do not collapse through it.
    let c2 = el(&mut doc, body, "div", "width: 300px; display: flow-root");
    let block = range(&mut doc, c2, "display: block");
    let upper = el(&mut doc, body, "input", "");
    doc.set_attribute(upper, "type", "RANGE");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(size(&doc, inline), (129.0, 16.0), "Chrome 159: 129x16");
    // Chrome 159 puts the inline one at x 2, past its margin; rinch's line
    // ignores every atomic inline's horizontal margins (#1405).
    assert_eq!(
        size(&doc, upper),
        (129.0, 16.0),
        "`type` is case-insensitive"
    );
    assert_eq!(rect(&doc, block), (2.0, 2.0, 129.0, 16.0), "Chrome 159");
    // The block's margin box: 16 + 2 + 2.
    assert_eq!(size(&doc, c2).1, 20.0, "Chrome 159: a 20px container");
}

/// An author `width` or `height` replaces one axis and leaves the other
/// (no aspect ratio: `width: 300px` stays 16 tall), and padding and border go
/// outside the 129x16 content box. Chrome 159: 300x16, 129x40, and 145x32
/// for `padding: 5px; border: 3px solid`. The box has no ratio of its own,
/// but an author `aspect-ratio` sizes it as any box's.
#[test]
fn author_sizes_and_padding_apply_to_its_content_box() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let wide = range(&mut doc, body, "width: 300px");
    let tall = range(&mut doc, body, "height: 40px");
    let padded = range(&mut doc, body, "padding: 5px; border: 3px solid");
    let zero = range(&mut doc, body, "width: 0; min-width: 0");
    let ratio = range(&mut doc, body, "width: 300px; aspect-ratio: 2");
    let ratio_unsized = range(&mut doc, body, "aspect-ratio: 2");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(size(&doc, wide), (300.0, 16.0), "Chrome 159: 300x16");
    assert_eq!(size(&doc, tall), (129.0, 40.0), "Chrome 159: 129x40");
    assert_eq!(size(&doc, padded), (145.0, 32.0), "Chrome 159: 145x32");
    assert_eq!(size(&doc, zero), (0.0, 16.0), "Chrome 159: 0x16");
    // An author `aspect-ratio` does apply: Chrome 159 300x150, and 129x64.5
    // from the track's width (65 in rinch's layout, rounded to the pixel).
    assert_eq!(size(&doc, ratio), (300.0, 150.0), "Chrome 159: 300x150");
    assert_eq!(
        size(&doc, ratio_unsized),
        (129.0, 65.0),
        "Chrome 159: 129x64.5"
    );
}

/// The track is its size wherever it is laid out, and an unsized range does
/// not shrink below it. Chrome 159: 129 in a 50px block, 129 as a flex item
/// of a 50px row, 16 tall in a 5px-tall column (`min-height: auto`), 129 as a
/// `min-content` grid track (the next track starts at 133 + 2), 129 in a
/// float.
#[test]
fn it_keeps_its_size_in_every_formatting_context() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let narrow = el(&mut doc, body, "div", "width: 50px");
    let in_narrow = range(&mut doc, narrow, "");
    let row = el(&mut doc, body, "div", "display: flex; width: 50px");
    let in_row = range(&mut doc, row, "");
    let col = el(
        &mut doc,
        body,
        "div",
        "display: flex; flex-direction: column; align-items: flex-start; height: 5px",
    );
    let in_col = range(&mut doc, col, "");
    let grid = el(
        &mut doc,
        body,
        "div",
        "display: grid; grid-template-columns: min-content max-content",
    );
    let g1 = range(&mut doc, grid, "");
    let g2 = range(&mut doc, grid, "");
    let float_box = el(&mut doc, body, "div", "float: left");
    let floated = range(&mut doc, float_box, "");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(
        size(&doc, in_narrow),
        (129.0, 16.0),
        "Chrome 159: overflows"
    );
    assert_eq!(size(&doc, in_row), (129.0, 16.0), "Chrome 159: no shrink");
    assert_eq!(size(&doc, in_col), (129.0, 16.0), "Chrome 159: 16 tall");
    assert_eq!(rect(&doc, g1), (2.0, 2.0, 129.0, 16.0), "Chrome 159");
    assert_eq!(rect(&doc, g2).0, 135.0, "Chrome 159: the next track at 133");
    assert_eq!(size(&doc, floated), (129.0, 16.0), "Chrome 159");
    // Chrome 159's float is 133 wide, the range's margin box; rinch's is 129
    // while a line ignores an atomic inline's horizontal margins (#1405).
    assert!(
        size(&doc, float_box).0 >= 129.0,
        "the float holds the track"
    );
}

/// A range stands on its border-box bottom: its bottom margin hangs below the
/// baseline. Chrome 159, in a 40px line: the range's border box ends where a
/// zero-height `inline-block` (whose baseline is its bottom) stands, padded
/// and bordered too, and in a flex row with `align-items: baseline`. As a
/// replaced box, it stood on its margin box's bottom (2px higher).
#[test]
fn it_stands_on_its_border_box_bottom() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let line = el(&mut doc, body, "div", "font-size: 40px; line-height: 1");
    let mark = el(
        &mut doc,
        line,
        "span",
        "display: inline-block; width: 1px; height: 0",
    );
    let plain = range(&mut doc, line, "");
    let padded = range(&mut doc, line, "padding: 3px 0 7px; border: 2px solid");
    let row = el(
        &mut doc,
        body,
        "div",
        "display: flex; align-items: baseline; font-size: 40px; line-height: 1",
    );
    let text = el(&mut doc, row, "span", "");
    let t = doc.create_text("x");
    doc.append_child(text, t);
    let row_mark = el(&mut doc, row, "span", "width: 1px; height: 0");
    let in_row = range(&mut doc, row, "margin: 0");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(
        size(&doc, plain),
        (129.0, 16.0),
        "sized, so the line holds it"
    );
    let baseline = rect(&doc, mark).1;
    let bottom = |doc: &RinchDocument, id| {
        let (_, y, _, h) = rect(doc, id);
        y + h
    };
    assert_eq!(bottom(&doc, plain), baseline, "Chrome 159: on the baseline");
    assert_eq!(bottom(&doc, padded), baseline, "Chrome 159: padded too");
    // In the row, an empty item's baseline is its bottom edge (synthesized),
    // so it marks the row's baseline: the text's, below the row's top.
    let row_baseline = rect(&doc, row_mark).1;
    assert!(row_baseline > rect(&doc, text).1, "the text's baseline");
    assert_eq!(bottom(&doc, in_row), row_baseline, "Chrome 159: on it");
}

/// A `type` write alone sizes it and takes the size back: text field ↔
/// range ↔ checkbox, with no other change.
#[test]
fn a_type_change_alone_resizes_it() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let i = el(&mut doc, body, "input", "padding: 0; border: 0; margin: 0");
    doc.set_attribute(i, "type", "checkbox");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(size(&doc, i), (0.0, 0.0), "a checkbox stays unmodelled");
    doc.set_attribute(i, "type", "range");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(size(&doc, i), (129.0, 16.0), "now a range");
    doc.set_attribute(i, "type", "checkbox");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(size(&doc, i), (0.0, 0.0), "back to a checkbox");
}

/// Not modelled: a vertical `writing-mode`. Chrome 159 swaps the axes
/// (16x129); rinch's Stylo build does not parse `writing-mode`
/// (`layout.writing-mode.enabled` is off), so a vertical range is the
/// horizontal one. Pinned so the day the pref is turned on, the range's
/// measure is revisited (`range_track::range_content_size`).
#[test]
fn a_vertical_writing_mode_is_not_modelled() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let v = range(&mut doc, body, "writing-mode: vertical-lr");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(size(&doc, v), (129.0, 16.0), "Chrome 159: 16x129");
}
