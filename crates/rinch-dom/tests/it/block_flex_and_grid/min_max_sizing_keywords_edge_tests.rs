//! The edges #3823 left of the sizing keywords on min and max sizes (#3824):
//! a block child's `stretch` and the margins that collapse through its
//! parent, an absolute box's `stretch` room with both insets `auto` (Taffy's
//! for a box in its containing block, rinch's bake for one placed against a
//! block further up), a float's keywords beside earlier floats, an
//! `aspect-ratio` flex item's `min-height` keyword, and a definite size
//! clamped by `max-height` in a grid row.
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
