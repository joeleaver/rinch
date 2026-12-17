//! An absolutely positioned child's `stretch` min size in a grid (#3844), and
//! the room an absolutely positioned flex child's `stretch` and `fit-content`
//! sizes fill under `safe` alignment (#3845). Both are Taffy's, in rinch's
//! fork (`docs/internals/dependencies.md`, "Taffy Fork", item 45).
//!
//! Every number is Chrome 159's for the same markup (body margin 0, 800x600).
//! No number depends on a font: every box is declaration-sized.
use rinch_core::dom::DomTree;
use rinch_dom::RinchDocument;

fn doc(html: &str) -> RinchDocument {
    let mut d = RinchDocument::new();
    d.load_css("body { margin: 0; }");
    let body = d.body();
    d.set_inner_html(body, html);
    d.resolve_layout(800.0, 600.0);
    d
}

/// `#id`'s border box: x and y on screen, width, height.
fn rect(d: &RinchDocument, id: &str) -> (f32, f32, f32, f32) {
    let n = d.query_selector(&format!("#{id}")).expect(id);
    let l = d.tree.get(n.0).unwrap().layout;
    let (x, y) = rinch_dom::paint::compute_absolute_position(&d.tree, n.0, 1.0);
    (x as f32, y as f32, l.width, l.height)
}

/// A `top: 0; left: 0` absolutely positioned flex column 50px wide with
/// `min-height: stretch` and one 20px box at its end, in a 200x300 `display`
/// container (`rows` its grid rows, `area` the child's own style).
fn stretched_column(display: &str, rows: &str, area: &str) -> String {
    format!(
        "<div style='position:relative;display:{display};grid-template-rows:{rows};\
         width:200px;height:300px'>\
         <div id=c style='position:absolute;top:0;left:0;width:50px;min-height:stretch;\
         display:flex;flex-direction:column;justify-content:flex-end;{area}'>\
         <div id=k style='height:20px;flex:none'></div></div></div>"
    )
}

/// #3844: Chrome 159 lays the box's content out in all 300px of it, so the
/// 20px box is at 280 in a grid as in a block or a flex container. The grid
/// laid the box out at its 20px content height and grew it after, so the 20px
/// box sat at 0.
#[test]
fn a_grid_abspos_child_lays_its_content_out_at_its_stretch_min_height_issue_3844() {
    for display in ["grid", "flex", "block"] {
        let d = doc(&stretched_column(display, "none", ""));
        assert_eq!(rect(&d, "c"), (0.0, 0.0, 50.0, 300.0), "{display}: the box");
        assert_eq!(
            rect(&d, "k"),
            (0.0, 280.0, 50.0, 20.0),
            "{display}: its content"
        );
    }
}

/// #3844 in a grid area, the second of rows `100px 200px`: the box is the
/// area's 200 from 100, its 20px box at 280 (Chrome 159).
#[test]
fn a_grid_abspos_childs_stretch_min_height_is_its_areas_issue_3844() {
    let d = doc(&stretched_column("grid", "100px 200px", "grid-row:2"));
    assert_eq!(rect(&d, "c"), (0.0, 100.0, 50.0, 200.0), "the box");
    assert_eq!(rect(&d, "k"), (0.0, 280.0, 50.0, 20.0), "its content");
}

/// #3844 in the inline axis: `min-width: stretch` is 200, a 20px box at the
/// end of its row at 180 (Chrome 159).
#[test]
fn a_grid_abspos_child_lays_its_content_out_at_its_stretch_min_width_issue_3844() {
    let d = doc(
        "<div style='position:relative;display:grid;width:200px;height:300px'>\
         <div id=c style='position:absolute;top:0;left:0;height:50px;min-width:stretch;\
         display:flex;justify-content:flex-end'>\
         <div id=k style='width:20px;flex:none'></div></div></div>",
    );
    assert_eq!(rect(&d, "c"), (0.0, 0.0, 200.0, 50.0), "the box");
    assert_eq!(rect(&d, "k"), (180.0, 0.0, 20.0, 50.0), "its content");
}

/// #3844's fix keeps an absolutely positioned table's measured height whole: it
/// is the wrapper's, its caption included, and the table applies its own min
/// and max to its table box. Chrome 159, in a grid as in a block: a 20px
/// caption over a 30px row is 50 tall, under `min-height: 100px` 120 with a
/// 100px row, and `max-height: 10px` does not shrink it.
#[test]
fn a_grid_abspos_table_keeps_its_captions_in_its_height_issue_3844() {
    let cases = [
        ("height:auto", 50.0, 30.0),
        ("min-height:100px", 120.0, 100.0),
        ("max-height:10px", 50.0, 30.0),
    ];
    for display in ["grid", "block"] {
        for (sizes, table, row) in cases {
            let d = doc(&format!(
                "<div style='position:relative;display:{display};width:200px;height:300px'>\
                 <table id=t style='position:absolute;top:0;left:0;border-spacing:0;{sizes}'>\
                 <caption id=cap style='height:20px;padding:0'></caption>\
                 <tr><td id=td style='padding:0;height:30px;width:40px'></td></tr></table></div>"
            ));
            let label = format!("{display}, {sizes}");
            assert_eq!(rect(&d, "t"), (0.0, 0.0, 40.0, table), "{label}: the table");
            assert_eq!(
                rect(&d, "cap"),
                (0.0, 0.0, 40.0, 20.0),
                "{label}: its caption"
            );
            assert_eq!(rect(&d, "td"), (0.0, 20.0, 40.0, row), "{label}: its cell");
        }
    }
}

/// #3845: in a flex column 100px wide with 60px of right padding, an
/// absolutely positioned 20px-tall child with both horizontal insets `auto`,
/// holding two 110x10 boxes in a wrapping row (min-content 110, max-content
/// 220). Chrome 159 sizes a `safe` aligned child in the room its keyword gives
/// without the `safe` (centred: 100; from the end back: 100; from the start:
/// 160) and only then starts one that overflows at the start edge.
#[test]
fn a_safe_aligned_abspos_flex_child_is_sized_in_its_keywords_room_issue_3845() {
    let cases = [
        ("start", "width:fit-content", (0.0, 160.0)),
        ("start", "width:120px;min-width:stretch", (0.0, 160.0)),
        ("safe center", "width:fit-content", (0.0, 110.0)),
        ("safe center", "width:120px;min-width:stretch", (0.0, 120.0)),
        ("safe center", "width:stretch", (0.0, 100.0)),
        ("center", "width:fit-content", (-5.0, 110.0)),
        ("center", "width:120px;min-width:stretch", (-10.0, 120.0)),
        ("safe end", "width:fit-content", (0.0, 110.0)),
        ("end", "width:fit-content", (-10.0, 110.0)),
    ];
    for (align, sizes, want) in cases {
        let d = doc(&format!(
            "<div style='position:relative;display:flex;flex-direction:column;width:100px;\
             padding-right:60px;height:50px'>\
             <div id=c style='position:absolute;align-self:{align};{sizes};height:20px'>\
             <div style='display:flex;flex-wrap:wrap'>\
             <div style='width:110px;height:10px;flex:none'></div>\
             <div style='width:110px;height:10px;flex:none'></div></div></div></div>"
        ));
        let (x, _, w, _) = rect(&d, "c");
        assert_eq!((x, w), want, "align-self: {align}; {sizes}");
    }
}
