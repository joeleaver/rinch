//! How a grid sizes its tracks around its items (#3944, css-grid-1 11.4 to
//! 11.8): a grid item over a flexible track, the tracks that take a spanning
//! item's space, what an item's least contribution is, and the height a
//! grid's rows are sized against. And a table's empty columns, which our
//! tables size with the same steps.
//!
//! Every number is Chrome 159's for the same markup (body margin 0, 800x600),
//! and none depends on a font.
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

/// The height a grid's content gives it is not one its rows are sized to fit,
/// even where a `max-height` holds it, unless the width of an item depends on
/// its row's height; a height from outside is. Eight rows of
/// 40px content with `min` as their minimum, in a grid 200px tall: (parent,
/// grid, whether Chrome 159's rows overflow it at 40px rather than fit at 25).
#[test]
fn rows_fit_a_height_from_outside_the_grid_only() {
    for (parent, grid, overflow) in [
        (
            "position:relative;height:500px",
            "position:absolute;max-height:200px",
            true,
        ),
        (
            "display:flex;position:relative;height:500px",
            "position:absolute;max-height:200px",
            true,
        ),
        (
            "display:grid;position:relative;height:500px",
            "position:absolute;max-height:200px",
            true,
        ),
        (
            "display:flex;height:500px;align-items:center",
            "max-height:200px",
            true,
        ),
        (
            "display:flex;flex-direction:column",
            "max-height:200px",
            true,
        ),
        (
            "display:grid;height:500px;align-items:start",
            "max-height:200px",
            true,
        ),
        ("display:flex", "max-height:200px", false),
        (
            "display:flex;flex-direction:column;height:200px",
            "min-height:0",
            false,
        ),
        (
            "position:relative;height:500px",
            "position:absolute;height:200px",
            false,
        ),
    ] {
        for min in ["fit-content", "0", "20%"] {
            let row =
                format!("<div style='min-height:{min}'><div style='height:40px'></div></div>");
            let d = doc(&format!(
                "<div style='width:300px;{parent}'><div id=t style='display:grid;{grid}'>{}\
                 <div id=l style='min-height:{min}'><div style='height:40px'></div></div></div></div>",
                row.repeat(7)
            ));
            let (t, last) = (rect(&d, "t"), rect(&d, "l"));
            let chrome = if overflow { 280.0 } else { 175.0 };
            assert_eq!(
                (t.3, last.1 - t.1),
                (200.0, chrome),
                "{grid} in {parent}, min {min}"
            );
        }
    }

    // A dialog of `media` over a scrolling body and a 40px footer, 480px at
    // most: (the body's height, the footer's top). An item whose width
    // depends on its row's height has the rows sized again in the 480px, so
    // the body shrinks; any other leaves it at its 700px, out of the dialog.
    // A picture's row keeps the height its width gives it, 225px.
    let pixels = std::sync::Arc::<[u8]>::from(vec![255u8; 320 * 180 * 4]);
    rinch_core::image::register_rgba("picture-3944", 320, 180, pixels).unwrap();
    for (media, body, footer) in [
        ("<div style='aspect-ratio:2'></div>", 240.0, 500.0),
        (
            "<img src='rinch-image:picture-3944' style='display:block;width:100%;height:100%'>",
            215.0,
            500.0,
        ),
        (
            "<div style='display:flex'><div style='aspect-ratio:2;flex:1'></div></div>",
            240.0,
            500.0,
        ),
        (
            "<div><div style='aspect-ratio:2;height:100%'></div></div>",
            240.0,
            500.0,
        ),
        (
            "<div style='line-height:0'><div style='display:inline-block;aspect-ratio:2;height:100%'>\
             <div style='width:100px;height:50px'></div></div></div>",
            390.0,
            500.0,
        ),
        (
            "<div style='aspect-ratio:2;align-self:start'></div>",
            700.0,
            960.0,
        ),
        (
            "<div style='aspect-ratio:2;width:400px'></div>",
            700.0,
            960.0,
        ),
        (
            "<div><div style='aspect-ratio:2'></div></div>",
            700.0,
            960.0,
        ),
        (
            "<div style='line-height:0'><div style='display:inline-block;aspect-ratio:2'>\
             <div style='width:100px;height:50px'></div></div></div>",
            700.0,
            810.0,
        ),
    ] {
        let d = doc(&format!(
            "<div style='width:800px;height:600px;display:flex;align-items:center;justify-content:center'>\
             <div id=t style='display:grid;width:400px;max-height:480px'>{media}\
             <div id=b style='min-height:0;overflow:auto'><div style='height:700px'></div></div>\
             <div id=f style='height:40px'></div></div></div>"
        ));
        assert_eq!(rect(&d, "t"), (200.0, 60.0, 400.0, 480.0), "{media}");
        assert_eq!(
            (rect(&d, "b").3, rect(&d, "f").1),
            (body, footer),
            "{media}"
        );
    }
}

/// Percentage rows and row gaps are `auto` until the grid's content gives it
/// a height; every row is then sized again at that height, so the `auto` and
/// `1fr` ones fill what the percentages leave. (rows, grid's height, Chrome
/// 159's rows) beside a 220px sidebar over them all.
#[test]
fn rows_are_sized_again_once_a_percentage_has_a_height() {
    for (rows, height, chrome) in [
        ("10% auto 10%", "min-height:600px", vec![60.0, 480.0, 60.0]),
        ("10% 1fr 10%", "min-height:600px", vec![60.0, 480.0, 60.0]),
        ("20% auto", "min-height:600px", vec![120.0, 480.0]),
        ("auto 20%", "min-height:600px", vec![480.0, 120.0]),
        ("10% auto 10%", "", vec![22.0, 176.0, 22.0]),
        ("10% auto 10%", "max-height:100px", vec![10.0, 80.0, 10.0]),
    ] {
        for sidebar in ["overflow:auto", "min-height:0"] {
            let items: String = (chrome.iter().zip([30, 60, 20]).enumerate())
                .map(|(i, (_, h))| format!("<div id=r{i}><div style='height:{h}px'></div></div>"))
                .collect();
            let d = doc(&format!(
                "<div style='display:grid;grid-template-columns:120px 1fr;grid-template-rows:{rows};{height}'>\
                 <div style='grid-row:1/{};{sidebar}'><div style='height:220px'></div></div>{items}</div>",
                chrome.len() + 1
            ));
            let sizes: Vec<f32> = (0..chrome.len())
                .map(|i| rect(&d, &format!("r{i}")).3)
                .collect();
            assert_eq!(sizes, chrome, "{rows}, {height}, sidebar {sidebar}");
        }
    }
}

/// An empty cell, whatever it spans, leaves a table's empty columns their
/// share of the width: (middle column, Chrome 159's columns).
#[test]
fn an_empty_colspan_leaves_the_empty_columns_their_width() {
    for (middle, chrome) in [
        ("30%", [175.0, 150.0, 175.0]),
        ("100px", [200.0, 100.0, 200.0]),
    ] {
        for row in [
            "<td colspan=2></td><td></td>",
            "<td></td><td colspan=2></td>",
            "<td colspan=3></td>",
        ] {
            let d = doc(&format!(
                "<div style='width:500px'><table cellspacing=0 cellpadding=0 style='width:100%'>\
                 <tr><td colspan=3><div style='width:150px;height:9px'></div></td></tr>\
                 <tr><td id=a></td><td id=b style='width:{middle}'><div style='width:60px;height:9px'></div></td>\
                 <td id=c></td></tr><tr>{row}</tr></table></div>"
            ));
            assert_eq!(
                ["a", "b", "c"].map(|id| rect(&d, id).2),
                chrome,
                "{middle}, {row}"
            );
        }
    }
}

/// An empty item's padding and border are its minimum contribution, scroll
/// container or not, over flexible tracks too.
#[test]
fn an_empty_items_padding_holds_its_tracks() {
    for item in ["overflow:hidden", "", "min-width:0;min-height:0"] {
        for columns in ["auto 1fr", "1fr 1fr"] {
            let d = doc(&format!(
                "<div id=t style='display:grid;width:min-content;grid-template-columns:{columns}'>\
                 <div style='grid-column:1/-1;padding:8px;{item}'></div><div></div><div></div></div>"
            ));
            let (_, _, w, h) = rect(&d, "t");
            assert_eq!((w, h), (16.0, 16.0), "{item} over {columns}");
        }
    }
}

/// `fr` rows are sized again at the grid's final height where that changes
/// them: under a `max-height` less than the rows, or with flex factors that sum
/// to less than 1. (rows, grid's height, first row's content, Chrome 159's
/// rows) beside a 120px sidebar with no minimum.
#[test]
fn flexible_rows_fit_the_final_height() {
    for (rows, height, first, chrome) in [
        ("auto 1fr", "max-height:80px", 50, (50.0, 30.0)),
        ("30px 1fr", "max-height:80px", 0, (30.0, 50.0)),
        ("1fr 1fr", "max-height:80px", 50, (50.0, 30.0)),
        ("auto 1fr", "", 50, (50.0, 70.0)),
        ("auto 1fr", "min-height:300px", 50, (50.0, 250.0)),
        ("auto 0.5fr", "", 40, (60.0, 20.0)),
        ("auto 0.5fr", "max-height:80px", 50, (65.0, 15.0)),
        ("auto 0.5fr", "min-height:300px", 50, (175.0, 125.0)),
    ] {
        let d = doc(&format!(
            "<div style='display:grid;grid-template-rows:{rows};{height}'>\
             <div style='grid-row:1/3;grid-column:1;min-height:0'><div style='height:120px'></div></div>\
             <div id=a style='grid-row:1;grid-column:2'><div style='height:{first}px'></div></div>\
             <div id=b style='grid-row:2;grid-column:2;min-height:0'></div></div>"
        ));
        assert_eq!(
            (rect(&d, "a").3, rect(&d, "b").3),
            chrome,
            "{rows}, {height}, first row {first}"
        );
    }
}

/// A grid at its min- or max-content width gives its `auto` tracks an item's
/// minimum contribution, 0 with `min-width: 0`, and at max-content room up to
/// their limits: (width, columns, item's columns and minimum, Chrome 159's
/// tracks) around 100px of content.
#[test]
fn a_content_sized_grid_counts_minimum_contributions() {
    for (width, columns, span, min, chrome) in [
        ("min-content", "auto 20px", 1, "0", (0.0, 20.0)),
        ("min-content", "auto 20px", 1, "auto", (100.0, 20.0)),
        ("min-content", "auto 20px", 2, "0", (0.0, 20.0)),
        ("min-content", "auto 20px", 2, "30px", (10.0, 20.0)),
        ("min-content", "auto 20px", 2, "auto", (80.0, 20.0)),
        ("max-content", "auto 20px", 2, "0", (80.0, 20.0)),
        (
            "max-content",
            "fit-content(40px) 20px",
            1,
            "0",
            (40.0, 20.0),
        ),
        (
            "max-content",
            "fit-content(40px) 20px",
            1,
            "auto",
            (100.0, 20.0),
        ),
        (
            "max-content",
            "fit-content(40px) minmax(20px,60px)",
            2,
            "0",
            (40.0, 60.0),
        ),
    ] {
        let d = doc(&format!(
            "<div style='display:grid;grid-template-columns:{columns};width:{width}'>\
             <div style='grid-column:1/span {span};min-width:{min}'><div style='width:100px;height:9px'></div></div>\
             <div id=a style='grid-row:2;grid-column:1'></div><div id=b style='grid-row:2;grid-column:2'></div></div>"
        ));
        assert_eq!(
            (rect(&d, "a").2, rect(&d, "b").2),
            chrome,
            "{width}, {columns}, over {span}, min {min}"
        );
    }
}
