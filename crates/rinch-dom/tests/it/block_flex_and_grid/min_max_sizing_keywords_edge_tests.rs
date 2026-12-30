//! The edges #3823 left of the sizing keywords on min and max sizes (#3824):
//! a block child's `stretch` and the margins that collapse through its
//! parent, an absolute box's `stretch` room with both insets `auto` (Taffy's
//! for a box in its containing block, rinch's bake for one placed against a
//! block further up), a float's keywords beside earlier floats, an
//! `aspect-ratio` flex item's `min-height` keyword, and a definite size
//! clamped by `max-height` in a grid row. And the sizes #3944 left: a flex
//! box's own `stretch` min and max, `flex-basis: content` (also in a row sized
//! by its content), a grid item over a flexible track, and the tracks that
//! take a spanning item's space.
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

/// A grid item of 100px content over the two tracks of `tracks`, one of them
/// flexible, does not hold the flexible one at its content (#3944): (grid
/// size, tracks, item, Chrome 159's grid, item and first track), the same for
/// rows (`M` is `height`) and columns (`width`) but for a `min-content` size,
/// which is `auto` for a height.
#[test]
fn a_grid_item_over_a_flexible_track_has_no_automatic_minimum() {
    let case = |rows: bool, size: &str, tracks: &str, item: &str| {
        let (m, c, p, q) = if rows {
            ("height", "width", "row", "column")
        } else {
            ("width", "height", "column", "row")
        };
        let d = doc(&format!(
            "<div id=c style='display:grid;{};grid-template-{p}s:{tracks}'>\
             <div id=i style='grid-{p}:1/3;{}'><div style='{m}:100px;{c}:30px'></div></div>\
             <div id=t style='grid-{p}:1;grid-{q}:2;min-{m}:0;overflow:hidden'></div></div>",
            size.replace('M', m),
            item.replace('M', m)
        ));
        let along = |id| {
            let (_, _, w, h) = rect(&d, id);
            if rows { h } else { w }
        };
        (along("c"), along("i"), along("t"))
    };
    for (size, tracks, item, chrome) in [
        ("max-M:80px", "1fr 40px", "", (80.0, 80.0, 40.0)),
        ("max-M:80px", "1fr 40px", "min-M:70px", (80.0, 80.0, 40.0)),
        // A keyword size is not automatic: the content is the minimum.
        (
            "max-M:80px",
            "1fr 40px",
            "M:max-content",
            (80.0, 100.0, 60.0),
        ),
        (
            "max-M:80px",
            "1fr 40px",
            "M:min-content",
            (80.0, 100.0, 60.0),
        ),
        ("M:max-content", "1fr 40px", "", (100.0, 100.0, 60.0)),
        (
            "M:max-content",
            "1fr minmax(40px,1fr)",
            "",
            (100.0, 100.0, 50.0),
        ),
        ("M:300px", "1fr 40px", "", (300.0, 300.0, 260.0)),
        // No flexible track: the content is the minimum, up to the limits.
        ("M:min-content", "auto 40px", "", (100.0, 100.0, 60.0)),
        (
            "M:min-content",
            "minmax(auto,40px) 40px",
            "",
            (80.0, 80.0, 40.0),
        ),
    ] {
        for rows in [true, false] {
            assert_eq!(
                case(rows, size, tracks, item),
                chrome,
                "{item:?} over {tracks} in {size}, rows: {rows}"
            );
        }
    }
    let min = "M:min-content";
    assert_eq!(case(true, min, "1fr 40px", ""), (100.0, 100.0, 60.0));
    assert_eq!(case(false, min, "1fr 40px", ""), (40.0, 40.0, 0.0));
    // The flexible row takes the item's height at its column's width, and its margins.
    for (margin, chrome) in [("0", 60.0), ("5px 10px 15px 20px", 120.0)] {
        let d = doc(&format!(
            "<div id=c style='display:grid;width:130px;grid-template-rows:1fr 40px'>\
             <div style='grid-row:1/3;margin:{margin}'><div style='display:flex;flex-wrap:wrap'>{}\
             </div></div></div>",
            "<div style='flex:none;width:60px;height:20px'></div>".repeat(5)
        ));
        assert_eq!(rect(&d, "c").3, chrome, "margin: {margin}");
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

/// A sidebar over two tracks whose second holds an empty item (css-grid 11.5
/// and 11.5.1): an empty item limits its track to 0, so the first one takes
/// the sidebar's space, up to its content. (tracks, sidebar's content and
/// minimum, first item's minimum, Chrome 159's tracks), for rows and columns.
#[test]
fn a_track_of_an_empty_item_takes_no_room_from_a_spanning_one() {
    for (tracks, (content, min), first, chrome) in [
        ("auto auto", (100, "auto"), "0", (220.0, 0.0)),
        ("auto auto", (100, "auto"), "60px", (220.0, 0.0)),
        ("auto auto", (100, "auto"), "auto", (220.0, 0.0)),
        ("auto auto", (150, "0"), "0", (220.0, 0.0)),
        ("auto auto", (300, "auto"), "0", (260.0, 40.0)),
        ("min-content auto", (300, "0"), "0", (300.0, 0.0)),
        ("auto minmax(auto,40px)", (100, "auto"), "0", (220.0, 40.0)),
        // `fit-content()` caps its track's share and leaves it one.
        ("fit-content(40px) auto", (150, "0"), "0", (40.0, 110.0)),
        (
            "fit-content(40px) auto",
            (100, "auto"),
            "60px",
            (80.0, 20.0),
        ),
        ("fit-content(40px) auto", (300, "0"), "auto", (220.0, 80.0)),
    ] {
        for (p, q, m) in [("row", "column", "height"), ("column", "row", "width")] {
            let d = doc(&format!(
                "<div style='display:grid;width:600px;justify-content:start;\
                 grid-template-{p}s:{tracks};grid-template-{q}s:50px 50px'>\
                 <div style='grid-{p}:1/3;grid-{q}:1;min-{m}:{min}'><div style='{m}:{content}px'></div></div>\
                 <div id=a style='grid-{p}:1;grid-{q}:2;min-{m}:{first}'><div style='{m}:220px'></div></div>\
                 <div id=b style='grid-{p}:2;grid-{q}:2'></div></div>"
            ));
            let along = |id| {
                let (_, _, w, h) = rect(&d, id);
                if p == "row" { h } else { w }
            };
            assert_eq!(
                (along("a"), along("b")),
                chrome,
                "{p}s {tracks} under {content} (min {min}), first item's min {first}"
            );
        }
    }
}

/// A `min-height` keyword holds the item and not its row (#3944): in a 50px
/// grid the `auto` row is 50 tall, and 100 with an `auto` minimum.
#[test]
fn a_min_height_keyword_is_no_minimum_contribution() {
    for (min, chrome) in [
        ("auto", 100.0),
        ("min-content", 50.0),
        ("max-content", 50.0),
    ] {
        let d = doc(&format!(
            "<div style='display:grid;height:50px;grid-template-columns:50px 10px'>\
             <div id=i style='min-height:{min}'><div style='height:100px'></div></div>\
             <div id=t style='min-height:0'></div></div>"
        ));
        assert_eq!((rect(&d, "i").3, rect(&d, "t").3), (100.0, chrome), "{min}");
    }
}
