//! The edges #3823 left of the sizing keywords on min and max sizes (#3824):
//! a block child's `stretch` and the margins that collapse through its
//! parent, an absolute box's `stretch` room with both insets `auto` (Taffy's
//! for a box in its containing block, rinch's bake for one placed against a
//! block further up), a float's keywords beside earlier floats, an
//! `aspect-ratio` flex item's `min-height` keyword, and a definite size
//! clamped by `max-height` in a grid row. And the sizes #3944 left: a flex
//! box's own `stretch` min and max, and `flex-basis: content` (also in a row
//! sized by its content); its grids are in `grid_track_sizing_3944_tests`.
//!
//! Every number is Chrome 159's for the same markup (body margin 0, 800x600).
//! `WRAP` is two 100x20 boxes in a wrapping flex row (min-content 100x40,
//! max-content 200x20), so no number depends on a font.
use rinch_core::dom::DomTree;
use rinch_dom::RinchDocument;

const WRAP: &str = "<div style='display:flex;flex-wrap:wrap'>\
                    <div style='width:100px;height:20px;flex:none'></div>\
                    <div style='width:100px;height:20px;flex:none'></div></div>";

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

fn t_rect(html: &str) -> (f32, f32, f32, f32) {
    rect(&doc(html), "t")
}

/// A child with `margin: 10px 0` and `child` styles in a block 300px tall
/// with `parent` styles. A margin that collapses through the parent (no
/// padding or border at that edge, not a formatting-context root) is not taken
/// out of the stretch-fit height; it used to be, at every edge (280).
#[test]
fn block_stretch_keeps_the_margins_that_collapse_through_the_parent() {
    let case = |parent: &str, child: &str| {
        t_rect(&format!(
            "<div style='height:300px;{parent}'>\
             <div id=t style='margin:10px 0;{child}'></div></div>"
        ))
    };
    assert_eq!(case("", "min-height:stretch"), (0.0, 10.0, 800.0, 300.0));
    assert_eq!(case("", "height:stretch"), (0.0, 10.0, 800.0, 300.0));
    assert_eq!(case("", "height:500px;max-height:stretch").3, 300.0);
    assert_eq!(case("padding-top:1px", "min-height:stretch").3, 290.0);
    assert_eq!(case("padding-bottom:1px", "min-height:stretch").3, 290.0);
    let border = "border-top:1px solid;border-bottom:1px solid";
    assert_eq!(case(border, "min-height:stretch").3, 280.0);
    assert_eq!(case(border, "height:500px;max-height:stretch").3, 280.0);
    assert_eq!(case("display:flow-root", "min-height:stretch").3, 280.0);
    let after = t_rect(
        "<div style='height:300px'><div style='height:50px'></div>\
         <div id=t style='margin:10px 0;min-height:stretch'></div></div>",
    );
    assert_eq!(after, (0.0, 60.0, 800.0, 300.0), "after a sibling");
}

/// An absolute box whose containing block is its parent, 400x300 with
/// `padding: 10px 20px` (a 440x320 padding box): Taffy gives a `stretch`
/// size the room from where the box is aligned, as Chrome does.
#[test]
fn absolute_stretch_in_its_parent_starts_at_the_static_position() {
    let case = |parent: &str, before: &str, own: &str| {
        t_rect(&format!(
            "<div style='position:relative;width:400px;height:300px;padding:10px 20px;{parent}'>\
             {before}<div id=t style='position:absolute;{own}'>{WRAP}</div></div>"
        ))
    };
    let sib = "<div style='height:50px'></div>";
    for own in [
        "min-width:stretch;min-height:stretch",
        "width:stretch;height:stretch",
        "width:1000px;height:1000px;max-width:stretch;max-height:stretch",
    ] {
        assert_eq!(
            case("", sib, own),
            (20.0, 60.0, 420.0, 260.0),
            "block, {own}"
        );
        assert_eq!(
            case("display:flex", "", own),
            (20.0, 10.0, 420.0, 310.0),
            "flex, {own}"
        );
    }
    let centred = "display:flex;justify-content:center;align-items:center";
    assert_eq!(
        case(centred, "", "width:stretch;height:stretch"),
        (0.0, 0.0, 440.0, 320.0)
    );
    let rtl = "direction:rtl";
    assert_eq!(
        case(rtl, sib, "width:stretch;height:stretch"),
        (0.0, 60.0, 420.0, 260.0)
    );
    let grid = "display:grid";
    assert_eq!(
        case(grid, "", "min-width:stretch;min-height:stretch"),
        (0.0, 0.0, 440.0, 320.0)
    );
}

/// An absolute box placed against a containing block further up (an 800x300
/// relative block), inside `parent`: rinch bakes the room its static position
/// leaves on each axis. It baked the whole block (800x300).
#[test]
fn absolute_stretch_against_an_ancestor_starts_at_the_static_position() {
    let case = |parent: &str, own: &str| {
        t_rect(&format!(
            "<div style='position:relative;width:800px;height:300px'><div style='{parent}'>\
             <div id=t style='position:absolute;{own}'>{WRAP}</div></div></div>"
        ))
    };
    let padded = "padding-left:100px;padding-top:50px";
    assert_eq!(
        case(padded, "min-width:stretch"),
        (100.0, 50.0, 700.0, 20.0)
    );
    assert_eq!(
        case(padded, "min-height:stretch"),
        (100.0, 50.0, 200.0, 250.0)
    );
    assert_eq!(
        case(padded, "width:stretch;height:stretch"),
        (100.0, 50.0, 700.0, 250.0)
    );
    let max = "width:1000px;height:1000px;max-width:stretch;max-height:stretch";
    assert_eq!(case(padded, max), (100.0, 50.0, 700.0, 250.0));
    for k in ["min-content", "max-content", "fit-content"] {
        assert_eq!(
            case(padded, &format!("min-width:{k}")),
            (100.0, 50.0, 200.0, 20.0),
            "{k}"
        );
    }
    let rtl = "direction:rtl;padding:50px 100px 0 0";
    assert_eq!(
        case(rtl, "width:stretch;height:stretch"),
        (0.0, 50.0, 700.0, 250.0)
    );
    let after = t_rect(&format!(
        "<div style='position:relative;width:800px;height:300px'><div style='padding-left:100px'>\
         <div style='height:40px'></div><div id=t style='position:absolute;{max}'>{WRAP}</div>\
         </div></div>"
    ));
    assert_eq!(after, (100.0, 40.0, 700.0, 260.0), "after a sibling");
    let flex = "display:flex;height:200px;padding:10px 20px";
    let stretch = "width:stretch;height:stretch";
    assert_eq!(case(flex, stretch), (20.0, 10.0, 780.0, 290.0));
    let ends = format!("{flex};justify-content:flex-end;align-items:flex-end");
    assert_eq!(
        case(&ends, "min-width:stretch;min-height:stretch"),
        (0.0, 0.0, 780.0, 210.0)
    );
    let mixed = format!("{flex};justify-content:center;align-items:flex-end");
    assert_eq!(case(&mixed, stretch), (0.0, 0.0, 800.0, 210.0));
    let grid = "display:grid;height:200px;padding:10px 20px;align-items:center";
    assert_eq!(case(grid, stretch), (20.0, 0.0, 780.0, 220.0));
}

/// A float beside a 120px float in a 300px block: its `stretch` min or max
/// width is the whole containing block, so it drops below; a content keyword
/// is its content's. Rinch already gave Chrome's answers; pinned here.
#[test]
fn float_keywords_beside_an_earlier_float() {
    let case = |own: &str| {
        t_rect(&format!(
            "<div style='width:300px'><div style='float:left;width:120px;height:10px'></div>\
             <div id=t style='float:left;{own}'>{WRAP}</div></div>"
        ))
    };
    assert_eq!(case("min-width:stretch"), (0.0, 10.0, 300.0, 20.0));
    assert_eq!(
        case("width:400px;max-width:stretch"),
        (0.0, 10.0, 300.0, 20.0)
    );
    assert_eq!(case("min-width:fit-content"), (0.0, 10.0, 200.0, 20.0));
    assert_eq!(
        case("width:400px;max-width:min-content"),
        (120.0, 0.0, 100.0, 40.0)
    );
    assert_eq!(
        case("width:400px;max-width:fit-content"),
        (0.0, 10.0, 200.0, 20.0)
    );
}

/// A flex row item with `aspect-ratio: 1` over a 10x80 child, not stretched:
/// Chrome makes it 10x10 under every `min-height` keyword (the ratio's
/// transferred size, not its content's 80) and 80x80 under `min-height: 80px`.
/// Rinch already agreed; pinned here.
#[test]
fn aspect_ratio_flex_item_min_height_keywords() {
    let case = |min: &str| {
        t_rect(&format!(
            "<div style='display:flex;width:500px;align-items:flex-start'>\
             <div id=t style='aspect-ratio:1;min-height:{min}'>\
             <div style='height:80px;width:10px'></div></div></div>"
        ))
    };
    assert_eq!(case("auto"), (0.0, 0.0, 10.0, 80.0));
    for k in ["min-content", "max-content", "fit-content", "stretch"] {
        assert_eq!(case(k), (0.0, 0.0, 10.0, 10.0), "{k}");
    }
    assert_eq!(case("80px"), (0.0, 0.0, 80.0, 80.0));
}

/// `height: 100px; max-height: 40px` in an `auto` grid row: the row is 40,
/// and so is the grid (it was 100, the unclamped size in the item's minimum
/// contribution). A flex column already agreed.
#[test]
fn a_definite_size_clamped_by_max_height_sizes_the_row() {
    let case = |container: &str| {
        let d = doc(&format!(
            "<div id=g style='{container};width:200px'>\
             <div id=t style='height:100px;max-height:40px'></div></div>"
        ));
        (rect(&d, "g").3, rect(&d, "t").3)
    };
    assert_eq!(case("display:grid;grid-template-rows:auto"), (40.0, 40.0));
    assert_eq!(case("display:flex;flex-direction:column"), (40.0, 40.0));
}

/// `min-height`, `max-height` and `min-width: stretch` on a flex box that is a
/// block child, which ignored them (#3944): (parent, box, Chrome 159's
/// `width, height`). A parent whose height is not definite makes them nothing,
/// a column flex box's `min-height` included.
#[test]
fn a_flex_box_in_a_block_stretches_its_min_and_max() {
    let fixed = "height:300px";
    let column = "display:flex;flex-direction:column";
    for (parent, own, chrome) in [
        (fixed, "min-height:stretch", (800.0, 300.0)),
        (fixed, "min-height:-webkit-fill-available", (800.0, 300.0)),
        (
            fixed,
            "flex-direction:column;min-height:stretch",
            (800.0, 300.0),
        ),
        (
            fixed,
            "min-height:stretch;margin:10px 0;padding:5px",
            (800.0, 300.0),
        ),
        (
            "height:300px;padding-top:9px",
            "min-height:stretch;margin:10px 0 0",
            (800.0, 290.0),
        ),
        (
            fixed,
            "min-height:stretch;padding:5px;box-sizing:border-box",
            (800.0, 300.0),
        ),
        (fixed, "height:500px;max-height:stretch", (800.0, 300.0)),
        (fixed, "min-height:stretch;max-height:80px", (800.0, 300.0)),
        (fixed, "float:left;min-height:stretch", (40.0, 300.0)),
        (
            "width:300px",
            "min-width:stretch;width:50px;margin:0 10px",
            (280.0, 20.0),
        ),
        ("", "min-height:stretch", (800.0, 20.0)),
        ("min-height:300px", "min-height:stretch", (800.0, 20.0)),
        (
            &format!("{fixed};{column}"),
            "min-height:stretch",
            (800.0, 300.0),
        ),
        (
            &format!("min-height:300px;{column}"),
            "min-height:stretch",
            (800.0, 20.0),
        ),
        (
            "height:300px;display:grid",
            "min-height:stretch",
            (800.0, 300.0),
        ),
    ] {
        let (_, _, w, h) = t_rect(&format!(
            "<div style='{parent}'><div id=t style='display:flex;{own}'>\
             <div style='width:40px;height:20px'></div></div></div>"
        ));
        assert_eq!((w, h), chrome, "{own} in {parent:?}");
    }
}

/// `flex-basis: content` is the item's content size, not its `width` or
/// `height` (#3944): (container, item, Chrome 159's container and item sizes
/// along the main axis, and the item's across it), around a 70x30 box.
#[test]
fn a_content_flex_basis_is_not_the_main_size() {
    let column = "display:flex;flex-direction:column;align-items:flex-start;width:300px";
    let row = "display:flex;align-items:flex-start;width:400px";
    for (container, item, chrome) in [
        (column, "0 0 content;height:100px", (30.0, 30.0, 70.0)),
        (column, "0 0 auto;height:100px", (100.0, 100.0, 70.0)),
        (column, "0 0 content;height:10px", (30.0, 30.0, 70.0)),
        (
            column,
            "0 0 content;height:100px;max-height:20px",
            (20.0, 20.0, 70.0),
        ),
        (
            column,
            "0 0 content;height:100px;min-height:60px",
            (60.0, 60.0, 70.0),
        ),
        (
            column,
            "0 0 content;height:100px;padding:5px 7px",
            (40.0, 40.0, 84.0),
        ),
        (
            column,
            "0 0 content;height:100px;padding:5px 7px;box-sizing:border-box",
            (40.0, 40.0, 84.0),
        ),
        (
            column,
            "0 0 content;height:100px;width:80px;aspect-ratio:2",
            (40.0, 40.0, 80.0),
        ),
        (
            column,
            "0 0 content;height:100px;aspect-ratio:2",
            (35.0, 35.0, 70.0),
        ),
        (
            &format!("{column};height:400px"),
            "0 0 content;height:50%",
            (400.0, 30.0, 70.0),
        ),
        (
            &format!("{column};height:200px"),
            "1 0 content;height:100px",
            (200.0, 200.0, 70.0),
        ),
        (row, "0 0 content;width:200px", (400.0, 70.0, 30.0)),
        (row, "0 0 auto;width:200px", (400.0, 200.0, 30.0)),
        (row, "0 0 content;width:10px", (400.0, 70.0, 30.0)),
        (row, "0 0 content;width:50%", (400.0, 70.0, 30.0)),
        (
            row,
            "0 0 content;width:200px;max-width:40px",
            (400.0, 40.0, 30.0),
        ),
        (
            row,
            "0 0 content;width:200px;padding:5px 7px",
            (400.0, 84.0, 40.0),
        ),
        (
            row,
            "0 0 content;width:200px;height:80px;aspect-ratio:2",
            (400.0, 160.0, 80.0),
        ),
        (
            row,
            "0 0 content;width:200px;height:80px;aspect-ratio:2;padding:5px 7px",
            (400.0, 174.0, 90.0),
        ),
        // The ratio is of the content box under an `auto` basis too.
        (
            row,
            "0 0 auto;height:80px;aspect-ratio:2;padding:5px 7px",
            (400.0, 174.0, 90.0),
        ),
        // The container is sized by the item's `width`, its contribution.
        (
            "display:flex;width:max-content",
            "0 0 content;width:200px",
            (200.0, 70.0, 30.0),
        ),
        (
            "display:flex;flex-wrap:wrap;width:min-content",
            "0 0 content;width:200px",
            (200.0, 70.0, 30.0),
        ),
    ] {
        let d = doc(&format!(
            "<div id=c style='{container}'><div id=t style='flex:{item}'>\
             <div style='width:70px;height:30px'></div></div></div>"
        ));
        let ((_, _, cw, ch), (_, _, w, h)) = (rect(&d, "c"), rect(&d, "t"));
        let got = if container.contains("column") {
            (ch, h, w)
        } else {
            (cw, w, h)
        };
        assert_eq!(got, chrome, "flex: {item} in {container}");
    }
}

/// A row sized to fit its content counts the `width` of a `flex-basis:
/// content` item, its contribution, and not its basis (css-flexbox 9.9.1):
/// (item, Chrome 159's row, the same at a wrapping min-content width) around
/// 480px of content and a 30px sibling.
#[test]
fn a_row_fits_the_width_of_a_content_basis_item() {
    let words = "<span style='display:inline-block;width:60px;height:20px'></span>".repeat(8);
    for (item, chrome, wrapping) in [
        ("0 1 content;width:150px", 180.0, 150.0),
        ("0 0 content;width:150px", 180.0, 150.0),
        ("1 1 content;width:150px;overflow:hidden", 180.0, 150.0),
        ("0 1 content;width:500px", 530.0, 500.0),
        ("0 1 content;width:150px;max-width:90px", 120.0, 90.0),
        ("0 1 auto;width:150px", 180.0, 150.0),
    ] {
        for (row, chrome) in [
            ("float:left", chrome),
            ("position:absolute", chrome),
            ("width:fit-content", chrome),
            ("align-self:center", chrome),
            ("width:max-content", chrome),
            ("width:min-content", chrome),
            ("width:max-content;flex-wrap:wrap", chrome),
            ("width:min-content;flex-wrap:wrap", wrapping),
        ] {
            let outer = if row.starts_with("align-self") {
                "display:flex;flex-direction:column"
            } else {
                ""
            };
            let d = doc(&format!(
                "<div style='width:600px;font-size:0;line-height:0;{outer}'>\
                 <div id=t style='display:flex;{row}'><div style='flex:{item}'>{words}</div>\
                 <div style='flex:none;width:30px;height:12px'></div></div></div>"
            ));
            assert_eq!(rect(&d, "t").2, chrome, "flex: {item} in {row}");
        }
    }
}

/// An `aspect-ratio: 2` item with a `content` basis takes no width through its
/// ratio from the room around a row that has no height, and none below its
/// 90px content from the height a row has (#3944): (row, item, Chrome 159's
/// row and item).
#[test]
fn a_ratio_items_width_is_not_from_the_room_around_the_row() {
    for (row, item, chrome) in [
        ("", "", ((90.0, 45.0), (90.0, 45.0))),
        ("", "width:100px", ((100.0, 45.0), (90.0, 45.0))),
        ("height:40px", "", ((90.0, 40.0), (90.0, 40.0))),
        ("height:40px", "width:100px", ((100.0, 40.0), (90.0, 40.0))),
    ] {
        for out_of_flow in ["position:absolute", "float:left"] {
            let d = doc(&format!(
                "<div style='position:relative;width:600px'><div id=t style='{out_of_flow};display:flex;{row}'>\
                 <div id=i style='aspect-ratio:2;flex:0 1 content;{item}'>\
                 <div style='width:90px;height:20px'></div></div></div></div>"
            ));
            let (t, i) = (rect(&d, "t"), rect(&d, "i"));
            let sizes = ((t.2, t.3), (i.2, i.3));
            assert_eq!(sizes, chrome, "{item:?} in {out_of_flow};{row}");
        }
    }
}

/// The height an absolute box has through its ratio, held by its `min-height`
/// and `max-height`, is one a child's `height: 50%` is of; one from its
/// content is not. (box, Chrome 159's box height and child height).
#[test]
fn an_absolute_boxs_ratio_height_is_definite() {
    for (style, chrome) in [
        ("aspect-ratio:2", (100.0, 50.0)),
        ("aspect-ratio:2;max-height:60px", (60.0, 30.0)),
        ("aspect-ratio:2;min-height:160px", (160.0, 80.0)),
        ("max-height:60px", (0.0, 0.0)),
    ] {
        let d = doc(&format!(
            "<div style='position:relative;width:400px;height:400px'>\
             <div id=t style='position:absolute;width:200px;{style}'><div id=i style='height:50%'></div></div></div>"
        ));
        assert_eq!((rect(&d, "t").3, rect(&d, "i").3), chrome, "{style}");
    }
}

/// An item of a column whose `width` is a content keyword is as tall as at
/// that width, not at the column's: three 150x20 boxes that wrap, in 400px.
#[test]
fn a_column_measures_an_items_height_at_its_keyword_width() {
    for (width, chrome) in [
        ("max-content", (450.0, 20.0)),
        ("min-content", (150.0, 60.0)),
        ("fit-content", (400.0, 40.0)),
        ("auto", (400.0, 40.0)),
    ] {
        let d = doc(&format!(
            "<div style='display:flex;flex-direction:column;width:400px'>\
             <div id=t style='display:flex;flex-wrap:wrap;width:{width}'>{}</div></div>",
            "<div style='flex:none;width:150px;height:20px'></div>".repeat(3)
        ));
        let t = rect(&d, "t");
        assert_eq!((t.2, t.3), chrome, "{width}");
    }
}
