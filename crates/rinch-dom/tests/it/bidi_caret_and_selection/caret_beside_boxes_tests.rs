//! Carets beside inline boxes, which hold no bytes of the text: at a line
//! boundary next to one (#1903, #1711), and on the logical side of one in
//! right-to-left text (#1835).

use rinch_core::dom::{CaretAffinity, DomContent, DomLayout, DomTree, NodeId};
use rinch_dom::RinchDocument;

const FACE: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");

fn doc(style: &str, inner: &str) -> (RinchDocument, NodeId) {
    use parley::fontique::{Blob, FontInfoOverride};
    let mut d = RinchDocument::new();
    d.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(FACE)),
        Some(FontInfoOverride {
            family_name: Some("ProbeFace"),
            ..Default::default()
        }),
    );
    let body = d.body();
    let c = d.create_element("div");
    d.set_attribute(c, "style", &format!("font:16px/25px ProbeFace;{style}"));
    d.append_child(body, c);
    d.set_inner_html(c, inner);
    d.resolve_layout(800.0, 600.0);
    (d, c)
}

fn caret(d: &RinchDocument, c: NodeId, byte: usize, a: CaretAffinity) -> (f32, f32) {
    d.query_caret_position_with_affinity(c.0, byte, a).unwrap()
}

/// `aaaa ` / `bbbb ` + the span's closing edge box / `cc` at 60px: the
/// downstream caret at the first character of line 2 is at that line's
/// start, not at line 1's end after the box (#1903); the upstream one at the
/// same byte stays at line 1's end. The selection of line 2 starts there too.
#[test]
fn the_caret_after_a_line_ending_in_an_edge_box_starts_the_next_line_issue_1903() {
    let (d, c) = doc(
        "width:60px",
        r#"aaaa <span style="padding:0 2px">bbbb </span>cc"#,
    );
    let lines: Vec<_> = {
        let il = d.tree.get(c.0).unwrap().text_layout.as_ref().unwrap();
        il.layout.lines().map(|l| l.text_range()).collect()
    };
    assert_eq!(lines, vec![0..5, 5..10, 10..12], "the lines of the fixture");
    assert_eq!(caret(&d, c, 10, CaretAffinity::Downstream), (0.0, 50.0));
    let (ux, uy) = caret(&d, c, 10, CaretAffinity::Upstream);
    assert_eq!(uy, 25.0, "upstream: line 1");
    assert!(ux > 40.0, "upstream: line 1's end, {ux}");
    // The caret before `c` is left of the one after it, on one line.
    let (x11, y11) = caret(&d, c, 11, CaretAffinity::Downstream);
    assert_eq!(y11, 50.0);
    assert!(x11 > 8.0, "{x11}");
    let rects = d.query_selection_rects(c.0, 10, 12);
    assert_eq!(rects.len(), 1, "{rects:?}");
    let (x, y, w, _) = rects[0];
    assert_eq!((x, y), (0.0, 50.0), "{rects:?}");
    assert!((w - 18.28).abs() < 0.1, "{rects:?}");
}

/// The upstream caret at the end of the text before an image alone on its
/// line is at that text's end, not at the start of the text after the image
/// (#1711): `alpha ` / `bravo` / image / `charlie` at 80px.
#[test]
fn the_upstream_caret_before_an_image_alone_on_its_line_ends_the_line_above_issue_1711() {
    let (d, c) = doc(
        "width:80px",
        r#"alpha bravo<img src="x.png" style="width:40px;height:16px">charlie"#,
    );
    let (ex, ey) = caret(&d, c, 10, CaretAffinity::Downstream);
    let (ux, uy) = caret(&d, c, 11, CaretAffinity::Upstream);
    assert_eq!(uy, ey, "on `bravo`'s line");
    assert!(ux > ex, "after the `o`: {ux} vs {ex}");
    let (dx, dy) = caret(&d, c, 11, CaretAffinity::Downstream);
    assert_eq!(dx, 0.0, "downstream: `charlie`'s start");
    assert!(dy > uy + 25.0, "below the image's line: {dy}");
}

/// A padded link in Hebrew text: its edge boxes sit on the logical side of
/// its text, so the caret past its end edge (where a character typed after
/// the link goes) is at the box's left edge, which is where the space after
/// the link starts; the caret inside the link at its end is at the box's
/// right edge, and so is the byte caret there, before the edge as in
/// left-to-right text and in Chrome 159 (#1835, #3870). The start edge is the mirror. Before the fix every
/// trailing side was the box's right edge, so the caret after the link was
/// 5px into it. The link's `direction` is left to right, so its end in Hebrew
/// is at its *left* padding, 9px, and its start at the right one, 5px (#3870;
/// Chrome 159 draws them so).
#[test]
fn edge_carets_of_a_padded_link_in_right_to_left_text_issue_1835() {
    let (mut d, c) = doc("width:400px", "");
    d.set_inner_html(
        c,
        r#"<p>שלום <a href="x" style="padding:0 5px 0 9px">אבג</a> עולם</p>"#,
    );
    d.resolve_layout(800.0, 600.0);
    let p = d.get_children(c)[0];
    let a = d.query_selector_all("a")[0];
    let edge = |end: bool, after: bool| d.query_inline_edge_caret(p.0, a.0, end, after).unwrap().0;
    // "שלום " is 9 bytes and "אבג" 6: the link is bytes 9..15.
    let space = d.query_selection_rects(p.0, 15, 16)[0];
    let after_link = space.0 + space.2;
    let (byte, _) = caret(&d, p, 15, CaretAffinity::Downstream);
    assert!(
        (edge(true, false) - byte).abs() < 0.01,
        "{} vs {byte}",
        edge(true, false)
    );
    assert!(
        (edge(true, true) - after_link).abs() < 0.01,
        "{} vs {after_link}",
        edge(true, true)
    );
    assert!(
        (edge(true, false) - edge(true, true) - 9.0).abs() < 0.01,
        "inside: 9px to its right"
    );
    // The start edge sits right of the link's text: the caret inside it is
    // where the first letter starts, at the box's left edge; the caret before
    // the link (where a character typed before it goes, joining "שלום ") is
    // before the box, 5px to the right, and so is the byte caret.
    let letter = d.query_selection_rects(p.0, 9, 11)[0];
    let first = letter.0 + letter.2;
    let (byte, _) = caret(&d, p, 9, CaretAffinity::Downstream);
    assert!(
        (edge(false, false) - byte).abs() < 0.01,
        "{} vs {byte}",
        edge(false, false)
    );
    assert!(
        (edge(false, true) - first).abs() < 0.01,
        "{} vs {first}",
        edge(false, true)
    );
    assert!(
        (edge(false, false) - first - 5.0).abs() < 0.01,
        "outside: 5px to its right, {}",
        edge(false, false)
    );
}

/// A 30px image at the start or the end of a `direction: rtl` paragraph of
/// Latin text: the box is a neutral between the paragraph's edge (right to
/// left) and `abc`, so it takes the paragraph's direction (#2542): first, it
/// is drawn at the right edge, right of `abc`; last, left of `abc` (Chrome
/// 157). The caret before it is on its right edge, the one after it on its
/// left — the side its own bidi level puts, as its line was reordered — and
/// a press past the right end of a line ending in it is before it, not
/// after. The caret used to follow the text beside the box, the reverse.
#[test]
fn carets_and_hits_beside_a_box_at_an_rtl_paragraphs_edges_issue_2542() {
    let img = r#"<img style="width:30px;height:10px">"#;
    for (inner, first) in [(format!("{img}abc"), true), (format!("abc{img}"), false)] {
        let (d, c) = doc("width:400px;direction:rtl", &inner);
        let i = d.query_selector_all("img")[0];
        let layout = &d
            .tree
            .get(c.0)
            .unwrap()
            .text_layout
            .as_ref()
            .unwrap()
            .layout;
        let line = layout.lines().next().unwrap();
        let (mut drawn, mut text) = (None, (f32::MAX, f32::MIN));
        for item in line.items() {
            match item {
                parley::layout::PositionedLayoutItem::InlineBox(b) if b.id == i.0 => {
                    drawn = Some(b.x)
                }
                parley::layout::PositionedLayoutItem::GlyphRun(g) => {
                    text = (g.offset(), g.offset() + g.advance())
                }
                _ => {}
            }
        }
        let x = drawn.unwrap();
        if first {
            assert_eq!(x, 370.0, "{inner}: at the right edge");
        } else {
            assert!(
                (x + 30.0 - text.0).abs() < 0.01,
                "{inner}: left of abc, {x} {text:?}"
            );
            assert!(text.1 > 399.9, "{inner}: abc at the right edge, {text:?}");
        }
        let side = |after: bool| d.query_inline_box_caret(c.0, i.0, after).unwrap().0;
        assert_eq!(
            (side(true), side(false)),
            (x, x + 30.0),
            "{inner}: after, before"
        );
        let at = |px: f32| rinch_dom::text_query::inline_box_at_point(layout, px, 5.0);
        // On the box: its id and which half.
        assert_eq!(at(x + 5.0), Some((i.0, false)), "{inner}: left half");
        assert_eq!(at(x + 25.0), Some((i.0, true)), "{inner}: right half");
    }
    // Past the right end of `<img>abc`'s line, which ends in the box: before
    // it, so no box side (the text caret answers).
    let (d, c) = doc("width:400px;direction:rtl", &format!("{img}abc"));
    let layout = &d
        .tree
        .get(c.0)
        .unwrap()
        .text_layout
        .as_ref()
        .unwrap()
        .layout;
    assert_eq!(
        rinch_dom::text_query::inline_box_at_point(layout, 405.0, 5.0),
        None
    );
    let (_, hit) = rinch_dom::text_query::caret_on_line(layout, "abc", 0, 405.0).unwrap();
    assert_eq!(hit, None, "no box side past the box's start");
}

/// `inner` at 20px on 40px lines, 400px wide.
fn twenty(dir: &str, inner: &str) -> (RinchDocument, NodeId) {
    let style = "font-size:20px;line-height:40px;font-kerning:none;width:400px";
    doc(&format!("{style};direction:{dir}"), inner)
}

#[track_caller]
fn near(got: f32, chrome: f32) {
    assert!((got - chrome).abs() < 0.2, "{got}, Chrome {chrome}");
}

/// The end padding of an element that holds its line's `<br>` is on that line
/// alone: the caret before `three` starts the next one, a point there finds it,
/// and a selection across the break covers all of `three` (#3870).
#[test]
fn an_edge_beside_a_forced_break_does_not_claim_the_next_line_issue_3870() {
    for (html, two_ends) in [
        (
            "one <span style='padding-right:13px'>two<br></span>three",
            76.0,
        ),
        // With both paddings, only beside text that runs the other way.
        (
            "one <span style='padding:0 13px 0 9px'>two<br></span>three \u{5d0}",
            85.0,
        ),
    ] {
        let (d, c) = twenty("ltr", html);
        let three = 8;
        for a in [CaretAffinity::Downstream, CaretAffinity::Upstream] {
            assert_eq!(caret(&d, c, three, a), (0.0, 40.0), "{a:?}");
            // The caret box is as tall as the font, centred in its 40px line.
            let (x, y, h) = d.query_caret_rect_with_affinity(c.0, three, a).unwrap();
            assert_eq!((x, y + h / 2.0), (0.0, 60.0), "the caret box, {a:?}");
        }
        let il = d.tree.get(c.0).unwrap().text_layout.as_ref().unwrap();
        let hit = |x, y| rinch_dom::text_query::grapheme_offset_in_inline(il, x, y);
        assert_eq!(
            (hit(0.0, 60.0), hit(two_ends, 20.0), hit(300.0, 20.0)),
            (three, 7, 7)
        );
        let rects = d.query_selection_rects(c.0, 4, 13);
        let below = rects.iter().find(|r| r.1 >= 40.0).expect("line 2 selected");
        assert_eq!(below.0, 0.0);
        near(below.2, 49.2);
    }
}

/// The caret at the start or end of a padded element where the text changes
/// direction (#3870), against the letter Chrome 159 draws it against: in the
/// line, where the next letter begins; at the line's start or end, the line's
/// outermost letter there, not the far side of the element's own word. The
/// Hebrew letters' widths are the machine's fallback font's.
#[test]
fn the_edge_of_an_element_of_two_directions_is_beside_the_right_letter_issue_3870() {
    let b = "<span style='padding:0 13px 0 9px'>";
    let (shalom, olam) = (
        "\u{5e9}\u{5dc}\u{5d5}\u{5dd}",
        "\u{5e2}\u{5d5}\u{5dc}\u{5dd}",
    );
    // The letter's bytes, and whether the caret is at its right.
    for (dir, html, end, letter, right) in [
        (
            "ltr",
            format!("a{b}m \u{5d1}</span>\u{5d2}"),
            true,
            5..7,
            true,
        ),
        (
            "rtl",
            format!("\u{5d0}{b}\u{5d1} m</span>d"),
            true,
            6..7,
            false,
        ),
        ("rtl", format!("use foo {b}bar</span>"), true, 0..1, false),
        (
            "ltr",
            format!("hello {shalom} {b}{olam}</span>"),
            true,
            6..8,
            true,
        ),
        (
            "rtl",
            format!("{b}def</span> ghi {shalom}"),
            false,
            6..7,
            true,
        ),
        (
            "ltr",
            format!("{b}{olam}</span> {shalom} hello"),
            false,
            15..17,
            false,
        ),
    ] {
        let (d, c) = twenty(dir, &html);
        let span = d.query_selector_all("span")[0];
        let rects = d.query_selection_rects(c.0, letter.start, letter.end);
        let &[(left, _, width, _)] = &rects[..] else {
            panic!("one letter, one box: {html}: {rects:?}")
        };
        let beside = if right { left + width } else { left };
        for after in [false, true] {
            let (x, y, _) = d.query_inline_edge_caret(c.0, span.0, end, after).unwrap();
            assert!((x - beside).abs() < 0.3, "{dir} {html}: {x}, not {beside}");
            assert_eq!(y, 0.0);
        }
    }
    // Digits between Hebrew words, whose level is above theirs: inside the
    // element, at its end the right of `2`, at its start the left of `1` (#3983).
    let (d, c) = twenty("ltr", &format!("{shalom} {b}12</span> {olam}"));
    let span = d.query_selector_all("span")[0];
    let &[(left, _, width, _)] = &d.query_selection_rects(c.0, 9, 11)[..] else {
        panic!("the digits are one box")
    };
    for (end, beside) in [(true, left + width), (false, left)] {
        let (x, ..) = d.query_inline_edge_caret(c.0, span.0, end, !end).unwrap();
        assert!((x - beside).abs() < 0.3, "end {end}: {x}, not {beside}");
    }
}

/// In a right-to-left paragraph a line of left-to-right text is highlighted
/// where its letters are, its first letter too, and each of its styles once.
#[test]
fn left_to_right_text_in_a_right_to_left_paragraph_is_selected_once_issue_3870() {
    let (d, c) = twenty("rtl", "abg<span style='color:red'>de</span>");
    // `a` 11.2 wide, `b` 12.3, `g` 12.3, `d` 12.3, `e` 11.7.
    for (start, end, x, width) in [
        (0, 1, 340.3, 11.2),
        (3, 4, 376.1, 12.3),
        (0, 5, 340.3, 59.7),
    ] {
        let rects = d.query_selection_rects(c.0, start, end);
        assert_eq!(rects.len(), 1, "{start}..{end}: {rects:?}");
        near(rects[0].0, x);
        near(rects[0].2, width);
    }
}

/// The highlight of a selected break is at the end of its line, left of what
/// is last there: Chrome 159 has it 140..147 for a 20px image at 147..167, as
/// it has it left of the text of a line that ends in none (#3983).
#[test]
fn a_break_after_an_image_is_highlighted_past_it_in_right_to_left_text_issue_3983() {
    let img = "<img style='width:20px;height:10px'>";
    for (end, room) in [("", 0.0), (img, 20.0)] {
        let (d, c) = twenty("rtl", &format!("\u{5d0}\u{5d1}{end}<br>\u{5d2}"));
        let letter = d.query_selection_rects(c.0, 2, 4)[0];
        let rects = d.query_selection_rects(c.0, 4, 5);
        assert_eq!(rects.len(), 1, "{end}: {rects:?}");
        // The image is selected with the break after it.
        near(rects[0].0 + rects[0].2, letter.0);
        let newline = letter.0 - room - rects[0].0;
        assert!((4.0..8.0).contains(&newline), "{end}: {rects:?}");
    }
}
