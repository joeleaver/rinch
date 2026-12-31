//! Positions written late: static positions that a line of text decides.

use super::*;

fn ib_page(align: &str, lead: &str) -> String {
    format!(
        r#"<div data-m="cb" style="{CBS}position: relative; font-size: 16px; line-height: 20px; text-align: {align}">{lead}<span data-m="ib" style="display: inline-block; width: 60px; height: 20px"><div data-m="a" style="position: absolute; left: 7px; top: 9px; width: 5px; height: 5px"></div><div data-m="s" style="position: absolute; width: 5px; height: 5px"></div></span></div>"#
    )
}

#[test]
fn c1_text_align_moves_the_inline_block_in_the_text_only_path() {
    for lead in [
        "",
        "<span data-m=\"sp\" style=\"display: inline-block; width: 50px; height: 10px\"></span>",
    ] {
        let mut doc = build(&ib_page("left", lead));
        let cb = m(&doc, "cb");
        let before = rects(&doc)["ib"];
        doc.set_style(cb, "text-align", "right");
        frame(&mut doc);
        assert_ne!(rects(&doc)["ib"], before, "control: the inline-block moved");
        twin(&doc, &ib_page("right", lead), "text-align changed");
    }
}

#[test]
fn c2_text_before_the_inline_block_changes() {
    let mut doc = build(&ib_page("left", r#"<span data-m="t">ab</span>"#));
    let t = m(&doc, "t");
    doc.set_text_content(t, "abcdefgh ijkl");
    frame(&mut doc);
    twin(
        &doc,
        &ib_page("left", r#"<span data-m="t">abcdefgh ijkl</span>"#),
        "text grew before the chip",
    );
    // letter-spacing on the lead span only
    doc.set_style(t, "letter-spacing", "3px");
    frame(&mut doc);
    twin(
        &doc,
        &ib_page(
            "left",
            r#"<span data-m="t" style="letter-spacing: 3px">abcdefgh ijkl</span>"#,
        ),
        "letter-spacing before the chip",
    );
}

/// ICB twin of c1 — the same late writer for the box main already corrected.
#[test]
fn c3_text_align_icb() {
    let p = |align: &str| ib_page(align, "").replace("position: relative;", "");
    let mut doc = build(&p("left"));
    let cb = m(&doc, "cb");
    doc.set_style(cb, "text-align", "right");
    frame(&mut doc);
    twin(&doc, &p("right"), "text-align changed (ICB)");
}

/// An anonymous block box between: text beside a block child.
#[test]
fn c4_anonymous_box_between() {
    let p = |h: u32| {
        format!(
            r#"<div data-m="cb" style="{CBS}position: relative; font-size: 16px; line-height: 20px;"><div data-m="blk" style="height: {h}px"></div>text <span>more<div data-m="a" style="position: absolute; left: 7px; top: 9px; width: 5px; height: 5px"></div><div data-m="s" style="position: absolute; width: 5px; height: 5px"></div></span></div>"#
        )
    };
    let mut doc = build(&p(10));
    doc.set_style(m(&doc, "blk"), "height", "33px");
    frame(&mut doc);
    twin(&doc, &p(33), "block above an anonymous box grew");
}
