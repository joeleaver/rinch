//! The sizing keywords on `min-width`/`max-width`/`min-height`/`max-height`
//! (#1275, #3820): `min-content`, `max-content`, `fit-content` and `stretch`.
//! They reached Taffy as `auto` until rinch's Taffy fork made `min_size` and
//! `max_size` `Dimension`s and resolved them where each algorithm sizes a box
//! (`docs/internals/dependencies.md`, "Taffy Fork").
//!
//! Every number is Chrome 159's for the same markup (body margin 0, 800x600),
//! in the order `auto`, `min-content`, `max-content`, `fit-content`, `stretch`.
//! The content is declaration-sized, so no number depends on a font: `WRAP` is
//! two 100x20 boxes in a wrapping flex row (100x40 at min-content, 200x20 at
//! max-content), `tall(h)` a block `h` tall.
use rinch_core::dom::DomTree;
use rinch_dom::RinchDocument;

const KEYWORDS: [&str; 5] = [
    "auto",
    "min-content",
    "max-content",
    "fit-content",
    "stretch",
];

const WRAP: &str = "<div style='display:flex;flex-wrap:wrap'>\
                    <div style='width:100px;height:20px;flex:none'></div>\
                    <div style='width:100px;height:20px;flex:none'></div></div>";

fn tall(h: u32) -> String {
    format!("<div style='height:{h}px'></div>")
}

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

/// For each keyword, `#t`'s size in the document `markup(keyword)` builds, against Chrome's.
fn check(label: &str, markup: impl Fn(&str) -> String, chrome: [(f32, f32); 5]) {
    for (k, want) in KEYWORDS.iter().zip(chrome) {
        let d = doc(&markup(k));
        let (_, _, w, h) = rect(&d, "t");
        assert_eq!((w, h), want, "{label}, `{k}`");
    }
}

/// #3820, the reported case: a 200px grid of four `1fr` rows, #a spanning two
/// with `min-height: min-content` over 150px of content, #b the other two.
/// Its automatic minimum is 0 (it spans flexible tracks, css-grid-1 §6.6).
///
/// Chrome 159: #a is 150 tall and overflows its 100px area; the rows do not
/// grow, so #b stays at y 100, 100 tall. (A `min-height: 150px` does grow
/// them: #a 150, #b at 150, 50 tall. Firefox 162 ignores the keyword here and
/// gives #a 100.) `minmax(min-content, 1fr)` rows grow too.
#[test]
fn the_reported_grid() {
    let markup = |min: &str| {
        format!(
            "<div style='display:grid;grid-template-rows:repeat(4,1fr);height:200px;width:200px'>\
             <div id=a style='grid-row:1 / span 2;min-height:{min}'>{}</div>\
             <div id=b style='grid-row:3 / span 2'></div></div>",
            tall(150)
        )
    };
    let d = doc(&markup("min-content"));
    assert_eq!(rect(&d, "a"), (0.0, 0.0, 200.0, 150.0), "#a");
    assert_eq!(rect(&d, "b"), (0.0, 100.0, 200.0, 100.0), "#b");
    let d = doc(&markup("150px"));
    assert_eq!(
        rect(&d, "a"),
        (0.0, 0.0, 200.0, 150.0),
        "control: a length grows the rows"
    );
    assert_eq!(
        rect(&d, "b"),
        (0.0, 150.0, 200.0, 50.0),
        "control: a length grows the rows"
    );
    // What grows the rows in Chrome 159 with no length: a `min-content` track minimum.
    let d = doc(&format!(
        "<div style='display:grid;grid-template-rows:repeat(4,minmax(min-content,1fr));height:200px;width:200px'>\
         <div id=a style='grid-row:1 / span 2'>{}</div>\
         <div id=b style='grid-row:3 / span 2'></div></div>",
        tall(150)
    ));
    assert_eq!(
        rect(&d, "a"),
        (0.0, 0.0, 200.0, 150.0),
        "minmax(min-content, 1fr)"
    );
    assert_eq!(
        rect(&d, "b"),
        (0.0, 150.0, 200.0, 50.0),
        "minmax(min-content, 1fr)"
    );
}

/// rinchmon's cards, every keyword: an item spanning two of four `1fr` rows of
/// a 100px grid, over 120px of content.
#[test]
fn a_grid_item_spanning_flexible_rows() {
    check(
        "grid over 1fr rows, min-height",
        |k| {
            format!(
                "<div style='display:grid;grid-template-rows:repeat(4,1fr);height:100px;width:200px'>\
                 <div id=t style='grid-row:1 / span 2;min-height:{k}'>{}</div>\
                 <div style='grid-row:3 / span 2'>{}</div></div>",
                tall(120),
                tall(10)
            )
        },
        [
            (200.0, 50.0),
            (200.0, 120.0),
            (200.0, 120.0),
            (200.0, 120.0),
            (200.0, 50.0),
        ],
    );
}

/// A `min-width` keyword grows the flexible columns an item spans, as a length
/// would, and the item's height is its content's at that width.
#[test]
fn a_grid_item_spanning_flexible_columns() {
    check(
        "grid over 1fr columns, min-width",
        |k| {
            format!(
                "<div style='display:grid;grid-template-columns:repeat(4,1fr);width:120px'>\
                 <div id=t style='grid-column:1 / span 2;min-width:{k}'>{WRAP}</div></div>"
            )
        },
        [
            (60.0, 40.0),
            (100.0, 40.0),
            (200.0, 20.0),
            (100.0, 40.0),
            (60.0, 40.0),
        ],
    );
}

#[test]
fn a_flex_column_item_min_height() {
    check(
        "flex column, min-height",
        |k| {
            format!(
                "<div style='display:flex;flex-direction:column;height:100px;width:200px'>\
                 <div id=t style='flex:1 1 0;overflow:hidden;min-height:{k}'>{}</div>\
                 <div style='flex:1 1 0'></div></div>",
                tall(120)
            )
        },
        [
            (200.0, 50.0),
            (200.0, 120.0),
            (200.0, 120.0),
            (200.0, 120.0),
            (200.0, 100.0),
        ],
    );
}

/// rinchmon#44: a scrolling list in a column that should be as tall as its
/// rows (`max-height: max-content`) rather than fill the column.
#[test]
fn a_flex_column_list_max_height() {
    check(
        "flex column list, max-height",
        |k| {
            format!(
                "<div style='display:flex;flex-direction:column;height:400px;width:200px'>\
                 <div id=t style='flex:1 1 27px;height:0;min-height:27px;max-height:{k};overflow-y:auto'>{}</div>\
                 <div style='height:10px;flex:none'></div></div>",
                tall(81)
            )
        },
        [
            (200.0, 390.0),
            (200.0, 81.0),
            (200.0, 81.0),
            (200.0, 81.0),
            (200.0, 390.0),
        ],
    );
}

#[test]
fn a_flex_row_item_min_and_max_width() {
    check(
        "flex row, min-width",
        |k| {
            format!(
                "<div style='display:flex;width:150px'>\
                 <div id=t style='flex:1 1 0;overflow:hidden;min-width:{k}'>{WRAP}</div>\
                 <div style='flex:1 1 0'></div></div>"
            )
        },
        [
            (75.0, 40.0),
            (100.0, 40.0),
            (200.0, 20.0),
            (150.0, 40.0),
            (150.0, 40.0),
        ],
    );
    check(
        "flex row, max-width",
        |k| {
            format!(
                "<div style='display:flex;width:500px'>\
                 <div id=t style='flex:1 1 0;max-width:{k}'>{WRAP}</div></div>"
            )
        },
        [
            (500.0, 20.0),
            (100.0, 40.0),
            (200.0, 20.0),
            (200.0, 20.0),
            (500.0, 20.0),
        ],
    );
}

/// A block in a block, its containing block `cb` wide and 300px tall.
fn in_block(cb: u32, item: &str) -> String {
    format!("<div style='width:{cb}px;height:300px'><div id=t style='{item}'>{WRAP}</div></div>")
}

#[test]
fn a_block_min_and_max_width() {
    check(
        "block in 150, min-width",
        |k| in_block(150, &format!("min-width:{k}")),
        [
            (150.0, 40.0),
            (150.0, 40.0),
            (200.0, 20.0),
            (150.0, 40.0),
            (150.0, 40.0),
        ],
    );
    check(
        "block in 50, min-width",
        |k| in_block(50, &format!("min-width:{k}")),
        [
            (50.0, 40.0),
            (100.0, 40.0),
            (200.0, 20.0),
            (100.0, 40.0),
            (50.0, 40.0),
        ],
    );
    check(
        "block in 800, max-width",
        |k| in_block(800, &format!("max-width:{k}")),
        [
            (800.0, 20.0),
            (100.0, 40.0),
            (200.0, 20.0),
            (200.0, 20.0),
            (800.0, 20.0),
        ],
    );
}

#[test]
fn a_block_min_and_max_height() {
    check(
        "block, height 10, min-height",
        |k| in_block(150, &format!("height:10px;min-height:{k}")),
        [
            (150.0, 10.0),
            (150.0, 40.0),
            (150.0, 40.0),
            (150.0, 40.0),
            (150.0, 300.0),
        ],
    );
    check(
        "block, height 500, max-height",
        |k| in_block(150, &format!("height:500px;max-height:{k}")),
        [
            (150.0, 500.0),
            (150.0, 40.0),
            (150.0, 40.0),
            (150.0, 40.0),
            (150.0, 300.0),
        ],
    );
    check(
        "block, auto height, min-height",
        |k| in_block(150, &format!("min-height:{k}")),
        [
            (150.0, 40.0),
            (150.0, 40.0),
            (150.0, 40.0),
            (150.0, 40.0),
            (150.0, 300.0),
        ],
    );
}

#[test]
fn a_float_min_and_max_width() {
    check(
        "float, min-width",
        |k| in_block(150, &format!("float:left;min-width:{k}")),
        [
            (150.0, 40.0),
            (150.0, 40.0),
            (200.0, 20.0),
            (150.0, 40.0),
            (150.0, 40.0),
        ],
    );
    check(
        "float, width 300, max-width",
        |k| in_block(150, &format!("float:left;width:300px;max-width:{k}")),
        [
            (300.0, 20.0),
            (100.0, 40.0),
            (200.0, 20.0),
            (150.0, 40.0),
            (150.0, 40.0),
        ],
    );
}

/// An atomic inline, which rinch lays out as a Taffy root.
#[test]
fn an_inline_block_min_and_max_size() {
    check(
        "inline-block in 150, min-width",
        |k| in_block(150, &format!("display:inline-block;min-width:{k}")),
        [
            (150.0, 40.0),
            (150.0, 40.0),
            (200.0, 20.0),
            (150.0, 40.0),
            (150.0, 40.0),
        ],
    );
    check(
        "inline-block in 800, width 300, max-width",
        |k| {
            in_block(
                800,
                &format!("display:inline-block;width:300px;max-width:{k}"),
            )
        },
        [
            (300.0, 20.0),
            (100.0, 40.0),
            (200.0, 20.0),
            (200.0, 20.0),
            (300.0, 20.0),
        ],
    );
    check(
        "inline-block in 800, max-width",
        |k| in_block(800, &format!("display:inline-block;max-width:{k}")),
        [
            (200.0, 20.0),
            (100.0, 40.0),
            (200.0, 20.0),
            (200.0, 20.0),
            (200.0, 20.0),
        ],
    );
    check(
        "inline-block in 800, height 10, min-height",
        |k| {
            in_block(
                800,
                &format!("display:inline-block;height:10px;min-height:{k}"),
            )
        },
        [
            (200.0, 10.0),
            (200.0, 20.0),
            (200.0, 20.0),
            (200.0, 20.0),
            (200.0, 300.0),
        ],
    );
}

#[test]
fn an_absolute_box_min_and_max_width() {
    let abs = |cb: u32, item: String| {
        format!(
            "<div style='position:relative;width:{cb}px;height:300px'>\
             <div id=t style='position:absolute;{item}'>{WRAP}</div></div>"
        )
    };
    check(
        "absolute in 150, min-width",
        |k| abs(150, format!("min-width:{k}")),
        [
            (150.0, 40.0),
            (150.0, 40.0),
            (200.0, 20.0),
            (150.0, 40.0),
            (150.0, 40.0),
        ],
    );
    check(
        "absolute in 800, left 0 right 0, max-width",
        |k| abs(800, format!("left:0;right:0;max-width:{k}")),
        [
            (800.0, 20.0),
            (100.0, 40.0),
            (200.0, 20.0),
            (200.0, 20.0),
            (800.0, 20.0),
        ],
    );
}

/// An absolute box whose containing block (800x300) is not its parent (100x50):
/// `stretch` and `fit-content` resolve against the containing block, which
/// Taffy, laying the box out in its parent, does not see.
#[test]
fn an_absolute_box_in_a_containing_block_that_is_not_its_parent() {
    let abs = |item: String| {
        format!(
            "<div style='position:relative;width:800px;height:300px'>\
             <div style='width:100px;height:50px'>\
             <div id=t style='position:absolute;{item}'>{WRAP}</div></div></div>"
        )
    };
    check(
        "width 600, max-width",
        |k| abs(format!("width:600px;max-width:{k}")),
        [
            (600.0, 20.0),
            (100.0, 40.0),
            (200.0, 20.0),
            (200.0, 20.0),
            (600.0, 20.0),
        ],
    );
    check(
        "min-width and min-height",
        |k| abs(format!("min-width:{k};min-height:{k}")),
        [
            (200.0, 20.0),
            (200.0, 20.0),
            (200.0, 20.0),
            (200.0, 20.0),
            (800.0, 300.0),
        ],
    );
}

/// A shrink-to-fit absolute box around a block with the `min-width`: in an
/// intrinsic contribution `stretch` counts as `auto`.
#[test]
fn a_min_width_inside_a_shrink_to_fit_box() {
    check(
        "a 50px child",
        |k| {
            format!(
                "<div style='position:relative;width:150px;height:300px'>\
                 <div id=t style='position:absolute'><div style='min-width:{k}'>\
                 <div style='width:50px;height:10px'></div></div></div></div>"
            )
        },
        [(50.0, 10.0); 5],
    );
}

/// An absolute box's own `min-height: stretch` is its containing block less its insets.
#[test]
fn an_absolute_box_min_height_stretch_less_its_insets() {
    let d = doc("<div style='position:relative;width:800px;height:300px'>\
         <div id=t style='position:absolute;display:grid;top:10px;left:5px;\
         min-width:stretch;min-height:stretch'><div style='width:30px;height:20px'></div></div></div>");
    let (_, _, w, h) = rect(&d, "t");
    assert_eq!((w, h), (795.0, 290.0));
}
