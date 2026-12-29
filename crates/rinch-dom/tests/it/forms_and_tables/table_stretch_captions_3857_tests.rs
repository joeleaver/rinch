//! #3857 — a table's `stretch` height (`height`, `min-height`, `max-height:
//! stretch`) is its wrapper's: its captions come out of it. rinch resolved
//! the keyword as the table box's, so the captions came on top of it (a
//! `min-height: stretch` table in a 300px box was 320 tall, and a grid
//! item's `height: stretch` 340, its captions counted twice; a block's
//! `height: stretch` was ignored). A length or percentage stays the table
//! box's (`min-height: 100%`, `max-height: 200px`).
//!
//! Every number is Chrome 159's, measured in a real Chrome with
//! `getBoundingClientRect`, relative to the 300px box: the table's
//! (wrapper's) top and height, the cell's top and height, and each
//! caption's top. The markup is
//! `<div style='position:relative;display:D;width:200px;height:300px;align-items:start'>
//! <table style='P;border-spacing:0;S'>CAPTIONS<tr><td style='padding:0;height:30px;width:40px'></td></tr></table></div>`,
//! `P` = `position:absolute;top:0;left:0` (`abs`), `position:absolute`
//! (`static`: the room runs from its static position) or nothing (`flow`),
//! and the cell 400px tall for `xh`; `D` = `column` is `flex; flex-direction:
//! column`. Nothing depends on the host's fonts.

use rinch_core::dom::DomTree;
use rinch_dom::RinchDocument;
use rinch_dom::testing::query_selector;

/// The captions, by name.
fn captions(name: &str) -> &'static str {
    match name {
        "one" => "<caption style='height:20px;padding:0'></caption>",
        "two" => {
            "<caption style='height:20px;padding:0'></caption>\
             <caption style='caption-side:bottom;height:15px;padding:0'></caption>"
        }
        "bottom" => "<caption style='caption-side:bottom;height:20px;padding:0'></caption>",
        "boxed" => {
            "<caption style='height:10px;padding:4px;border:3px solid;margin:2px 0'></caption>"
        }
        _ => panic!("no captions {name}"),
    }
}

/// The table's own style, by name.
fn table_style(name: &str) -> &'static str {
    match name {
        "h" => "height:stretch",
        "mh" => "min-height:stretch",
        "mhbp" => "min-height:stretch;padding:5px;border:3px solid",
        "hbp" => "height:stretch;padding:5px;border:3px solid",
        "hbpbb" => "height:stretch;padding:5px;border:3px solid;box-sizing:border-box",
        "mhtop" => "min-height:stretch;top:50px",
        "hmt" => "height:stretch;margin-top:10px",
        "xh" => "max-height:stretch",
        "mhh" => "min-height:stretch;height:100px",
        "hxh" => "height:stretch;max-height:200px",
        "mhpct" => "min-height:100%",
        "hfc" => "height:fit-content",
        "hmax" => "height:max-content",
        "hmin" => "height:min-content",
        "mhfc" => "min-height:fit-content",
        "xhfc" => "max-height:fit-content;height:200px",
        "hpx" => "height:100px;max-height:stretch",
        "h400" => "height:400px;max-height:stretch",
        "mhpx" => "min-height:200px;max-height:stretch",
        "hst_mh" => "height:stretch;min-height:290px",
        _ => panic!("no style {name}"),
    }
}

/// `display`, position, captions, style: table top and height, cell top and
/// height, each caption's top. Chrome 159.
const CHROME: &str = "
    grid abs one h: 0 300 20 280 0
    grid abs one mh: 0 300 20 280 0
    grid abs one mhbp: 0 300 28 264 0
    grid abs one hbp: 0 300 28 264 0
    grid abs one hbpbb: 0 300 28 264 0
    grid abs one mhtop: 50 250 70 230 50
    grid abs one hmt: 10 290 30 270 10
    grid abs one xh: 0 420 20 400 0
    grid abs one mhh: 0 300 20 280 0
    grid abs one hxh: 0 220 20 200 0
    grid abs one mhpct: 0 320 20 300 0
    grid abs two h: 0 300 20 265 0 285
    grid abs two mh: 0 300 20 265 0 285
    grid abs two mhbp: 0 300 28 249 0 285
    grid abs two hbp: 0 300 28 249 0 285
    grid abs two hbpbb: 0 300 28 249 0 285
    grid abs two mhtop: 50 250 70 215 50 285
    grid abs two hmt: 10 290 30 255 10 285
    grid abs two xh: 0 435 20 400 0 420
    grid abs two mhh: 0 300 20 265 0 285
    grid abs two hxh: 0 235 20 200 0 220
    grid abs two mhpct: 0 335 20 300 0 320
    grid abs bottom h: 0 300 0 280 280
    grid abs bottom mh: 0 300 0 280 280
    grid abs bottom mhbp: 0 300 8 264 280
    grid abs bottom hbp: 0 300 8 264 280
    grid abs bottom hbpbb: 0 300 8 264 280
    grid abs bottom mhtop: 50 250 50 230 280
    grid abs bottom hmt: 10 290 10 270 280
    grid abs bottom xh: 0 420 0 400 400
    grid abs bottom mhh: 0 300 0 280 280
    grid abs bottom hxh: 0 220 0 200 200
    grid abs bottom mhpct: 0 320 0 300 300
    grid abs boxed h: 0 300 28 272 2
    grid abs boxed mh: 0 300 28 272 2
    grid abs boxed mhbp: 0 300 36 256 2
    grid abs boxed hbp: 0 300 36 256 2
    grid abs boxed hbpbb: 0 300 36 256 2
    grid abs boxed mhtop: 50 250 78 222 52
    grid abs boxed hmt: 10 290 38 262 12
    grid abs boxed xh: 0 428 28 400 2
    grid abs boxed mhh: 0 300 28 272 2
    grid abs boxed hxh: 0 228 28 200 2
    grid abs boxed mhpct: 0 328 28 300 2
    grid flow one h: 0 300 20 280 0
    grid flow one mh: 0 300 20 280 0
    grid flow one mhbp: 0 300 28 264 0
    grid flow one hbp: 0 300 28 264 0
    grid flow one hbpbb: 0 300 28 264 0
    grid flow one hmt: 10 290 30 270 10
    grid flow one xh: 0 420 20 400 0
    grid flow one mhh: 0 300 20 280 0
    grid flow one hxh: 0 220 20 200 0
    grid flow one mhpct: 0 320 20 300 0
    grid flow two h: 0 300 20 265 0 285
    grid flow two mh: 0 300 20 265 0 285
    grid flow two mhbp: 0 300 28 249 0 285
    grid flow two hbp: 0 300 28 249 0 285
    grid flow two hbpbb: 0 300 28 249 0 285
    grid flow two hmt: 10 290 30 255 10 285
    grid flow two xh: 0 435 20 400 0 420
    grid flow two mhh: 0 300 20 265 0 285
    grid flow two hxh: 0 235 20 200 0 220
    grid flow two mhpct: 0 335 20 300 0 320
    grid flow bottom h: 0 300 0 280 280
    grid flow bottom mh: 0 300 0 280 280
    grid flow bottom mhbp: 0 300 8 264 280
    grid flow bottom hbp: 0 300 8 264 280
    grid flow bottom hbpbb: 0 300 8 264 280
    grid flow bottom hmt: 10 290 10 270 280
    grid flow bottom xh: 0 420 0 400 400
    grid flow bottom mhh: 0 300 0 280 280
    grid flow bottom hxh: 0 220 0 200 200
    grid flow bottom mhpct: 0 320 0 300 300
    grid flow boxed h: 0 300 28 272 2
    grid flow boxed mh: 0 300 28 272 2
    grid flow boxed mhbp: 0 300 36 256 2
    grid flow boxed hbp: 0 300 36 256 2
    grid flow boxed hbpbb: 0 300 36 256 2
    grid flow boxed hmt: 10 290 38 262 12
    grid flow boxed xh: 0 428 28 400 2
    grid flow boxed mhh: 0 300 28 272 2
    grid flow boxed hxh: 0 228 28 200 2
    grid flow boxed mhpct: 0 328 28 300 2
    block abs one h: 0 300 20 280 0
    block abs one mh: 0 300 20 280 0
    block abs one mhbp: 0 300 28 264 0
    block abs one hbp: 0 300 28 264 0
    block abs one hbpbb: 0 300 28 264 0
    block abs one mhtop: 50 250 70 230 50
    block abs one hmt: 10 290 30 270 10
    block abs one xh: 0 420 20 400 0
    block abs one mhh: 0 300 20 280 0
    block abs one hxh: 0 220 20 200 0
    block abs one mhpct: 0 320 20 300 0
    block abs two h: 0 300 20 265 0 285
    block abs two mh: 0 300 20 265 0 285
    block abs two mhbp: 0 300 28 249 0 285
    block abs two hbp: 0 300 28 249 0 285
    block abs two hbpbb: 0 300 28 249 0 285
    block abs two mhtop: 50 250 70 215 50 285
    block abs two hmt: 10 290 30 255 10 285
    block abs two xh: 0 435 20 400 0 420
    block abs two mhh: 0 300 20 265 0 285
    block abs two hxh: 0 235 20 200 0 220
    block abs two mhpct: 0 335 20 300 0 320
    block abs bottom h: 0 300 0 280 280
    block abs bottom mh: 0 300 0 280 280
    block abs bottom mhbp: 0 300 8 264 280
    block abs bottom hbp: 0 300 8 264 280
    block abs bottom hbpbb: 0 300 8 264 280
    block abs bottom mhtop: 50 250 50 230 280
    block abs bottom hmt: 10 290 10 270 280
    block abs bottom xh: 0 420 0 400 400
    block abs bottom mhh: 0 300 0 280 280
    block abs bottom hxh: 0 220 0 200 200
    block abs bottom mhpct: 0 320 0 300 300
    block abs boxed h: 0 300 28 272 2
    block abs boxed mh: 0 300 28 272 2
    block abs boxed mhbp: 0 300 36 256 2
    block abs boxed hbp: 0 300 36 256 2
    block abs boxed hbpbb: 0 300 36 256 2
    block abs boxed mhtop: 50 250 78 222 52
    block abs boxed hmt: 10 290 38 262 12
    block abs boxed xh: 0 428 28 400 2
    block abs boxed mhh: 0 300 28 272 2
    block abs boxed hxh: 0 228 28 200 2
    block abs boxed mhpct: 0 328 28 300 2
    block flow one h: 0 300 20 280 0
    block flow one mh: 0 300 20 280 0
    block flow one mhbp: 0 300 28 264 0
    block flow one hbp: 0 300 28 264 0
    block flow one hbpbb: 0 300 28 264 0
    block flow one hmt: 0 300 20 280 0
    block flow one xh: 0 420 20 400 0
    block flow one mhh: 0 300 20 280 0
    block flow one hxh: 0 220 20 200 0
    block flow one mhpct: 0 320 20 300 0
    block flow two h: 0 300 20 265 0 285
    block flow two mh: 0 300 20 265 0 285
    block flow two mhbp: 0 300 28 249 0 285
    block flow two hbp: 0 300 28 249 0 285
    block flow two hbpbb: 0 300 28 249 0 285
    block flow two hmt: 0 300 20 265 0 285
    block flow two xh: 0 435 20 400 0 420
    block flow two mhh: 0 300 20 265 0 285
    block flow two hxh: 0 235 20 200 0 220
    block flow two mhpct: 0 335 20 300 0 320
    block flow bottom h: 0 300 0 280 280
    block flow bottom mh: 0 300 0 280 280
    block flow bottom mhbp: 0 300 8 264 280
    block flow bottom hbp: 0 300 8 264 280
    block flow bottom hbpbb: 0 300 8 264 280
    block flow bottom hmt: 0 300 0 280 280
    block flow bottom xh: 0 420 0 400 400
    block flow bottom mhh: 0 300 0 280 280
    block flow bottom hxh: 0 220 0 200 200
    block flow bottom mhpct: 0 320 0 300 300
    block flow boxed h: 0 300 28 272 2
    block flow boxed mh: 0 300 28 272 2
    block flow boxed mhbp: 0 300 36 256 2
    block flow boxed hbp: 0 300 36 256 2
    block flow boxed hbpbb: 0 300 36 256 2
    block flow boxed hmt: 0 300 28 272 2
    block flow boxed xh: 0 428 28 400 2
    block flow boxed mhh: 0 300 28 272 2
    block flow boxed hxh: 0 228 28 200 2
    block flow boxed mhpct: 0 328 28 300 2
    flex abs one h: 0 300 20 280 0
    flex abs one mh: 0 300 20 280 0
    flex abs one mhbp: 0 300 28 264 0
    flex abs one hbp: 0 300 28 264 0
    flex abs one hbpbb: 0 300 28 264 0
    flex abs one mhtop: 50 250 70 230 50
    flex abs one hmt: 10 290 30 270 10
    flex abs one xh: 0 420 20 400 0
    flex abs one mhh: 0 300 20 280 0
    flex abs one hxh: 0 220 20 200 0
    flex abs one mhpct: 0 320 20 300 0
    flex abs two h: 0 300 20 265 0 285
    flex abs two mh: 0 300 20 265 0 285
    flex abs two mhbp: 0 300 28 249 0 285
    flex abs two hbp: 0 300 28 249 0 285
    flex abs two hbpbb: 0 300 28 249 0 285
    flex abs two mhtop: 50 250 70 215 50 285
    flex abs two hmt: 10 290 30 255 10 285
    flex abs two xh: 0 435 20 400 0 420
    flex abs two mhh: 0 300 20 265 0 285
    flex abs two hxh: 0 235 20 200 0 220
    flex abs two mhpct: 0 335 20 300 0 320
    flex abs bottom h: 0 300 0 280 280
    flex abs bottom mh: 0 300 0 280 280
    flex abs bottom mhbp: 0 300 8 264 280
    flex abs bottom hbp: 0 300 8 264 280
    flex abs bottom hbpbb: 0 300 8 264 280
    flex abs bottom mhtop: 50 250 50 230 280
    flex abs bottom hmt: 10 290 10 270 280
    flex abs bottom xh: 0 420 0 400 400
    flex abs bottom mhh: 0 300 0 280 280
    flex abs bottom hxh: 0 220 0 200 200
    flex abs bottom mhpct: 0 320 0 300 300
    flex abs boxed h: 0 300 28 272 2
    flex abs boxed mh: 0 300 28 272 2
    flex abs boxed mhbp: 0 300 36 256 2
    flex abs boxed hbp: 0 300 36 256 2
    flex abs boxed hbpbb: 0 300 36 256 2
    flex abs boxed mhtop: 50 250 78 222 52
    flex abs boxed hmt: 10 290 38 262 12
    flex abs boxed xh: 0 428 28 400 2
    flex abs boxed mhh: 0 300 28 272 2
    flex abs boxed hxh: 0 228 28 200 2
    flex abs boxed mhpct: 0 328 28 300 2
    flex flow one h: 0 300 20 280 0
    flex flow one mh: 0 300 20 280 0
    flex flow one mhbp: 0 300 28 264 0
    flex flow one hbp: 0 300 28 264 0
    flex flow one hbpbb: 0 300 28 264 0
    flex flow one hmt: 10 290 30 270 10
    flex flow one xh: 0 420 20 400 0
    flex flow one mhh: 0 300 20 280 0
    flex flow one hxh: 0 220 20 200 0
    flex flow one mhpct: 0 320 20 300 0
    flex flow two h: 0 300 20 265 0 285
    flex flow two mh: 0 300 20 265 0 285
    flex flow two mhbp: 0 300 28 249 0 285
    flex flow two hbp: 0 300 28 249 0 285
    flex flow two hbpbb: 0 300 28 249 0 285
    flex flow two hmt: 10 290 30 255 10 285
    flex flow two xh: 0 435 20 400 0 420
    flex flow two mhh: 0 300 20 265 0 285
    flex flow two hxh: 0 235 20 200 0 220
    flex flow two mhpct: 0 335 20 300 0 320
    flex flow bottom h: 0 300 0 280 280
    flex flow bottom mh: 0 300 0 280 280
    flex flow bottom mhbp: 0 300 8 264 280
    flex flow bottom hbp: 0 300 8 264 280
    flex flow bottom hbpbb: 0 300 8 264 280
    flex flow bottom hmt: 10 290 10 270 280
    flex flow bottom xh: 0 420 0 400 400
    flex flow bottom mhh: 0 300 0 280 280
    flex flow bottom hxh: 0 220 0 200 200
    flex flow bottom mhpct: 0 320 0 300 300
    flex flow boxed h: 0 300 28 272 2
    flex flow boxed mh: 0 300 28 272 2
    flex flow boxed mhbp: 0 300 36 256 2
    flex flow boxed hbp: 0 300 36 256 2
    flex flow boxed hbpbb: 0 300 36 256 2
    flex flow boxed hmt: 10 290 38 262 12
    flex flow boxed xh: 0 428 28 400 2
    flex flow boxed mhh: 0 300 28 272 2
    flex flow boxed hxh: 0 228 28 200 2
    flex flow boxed mhpct: 0 328 28 300 2
    grid abs two hfc: 0 65 20 30 0 50
    grid abs two hmax: 0 65 20 30 0 50
    grid abs two hmin: 0 65 20 30 0 50
    grid abs two mhfc: 0 65 20 30 0 50
    grid abs two xhfc: 0 235 20 200 0 220
    grid abs two hpx: 0 135 20 100 0 120
    grid abs two h400: 0 300 20 265 0 285
    grid abs two mhpx: 0 235 20 200 0 220
    grid abs two hst_mh: 0 325 20 290 0 310
    grid flow two hfc: 0 65 20 30 0 50
    grid flow two hmax: 0 65 20 30 0 50
    grid flow two hmin: 0 65 20 30 0 50
    grid flow two mhfc: 0 65 20 30 0 50
    grid flow two xhfc: 0 235 20 200 0 220
    grid flow two hpx: 0 135 20 100 0 120
    grid flow two h400: 0 435 20 400 0 420
    grid flow two mhpx: 0 235 20 200 0 220
    grid flow two hst_mh: 0 325 20 290 0 310
    block abs two hfc: 0 65 20 30 0 50
    block abs two hmax: 0 65 20 30 0 50
    block abs two hmin: 0 65 20 30 0 50
    block abs two mhfc: 0 65 20 30 0 50
    block abs two xhfc: 0 235 20 200 0 220
    block abs two hpx: 0 135 20 100 0 120
    block abs two h400: 0 300 20 265 0 285
    block abs two mhpx: 0 235 20 200 0 220
    block abs two hst_mh: 0 325 20 290 0 310
    block flow two hfc: 0 65 20 30 0 50
    block flow two hmax: 0 65 20 30 0 50
    block flow two hmin: 0 65 20 30 0 50
    block flow two mhfc: 0 65 20 30 0 50
    block flow two xhfc: 0 235 20 200 0 220
    block flow two hpx: 0 135 20 100 0 120
    block flow two h400: 0 300 20 265 0 285
    block flow two mhpx: 0 235 20 200 0 220
    block flow two hst_mh: 0 325 20 290 0 310
    flex abs two hfc: 0 65 20 30 0 50
    flex abs two hmax: 0 65 20 30 0 50
    flex abs two hmin: 0 65 20 30 0 50
    flex abs two mhfc: 0 65 20 30 0 50
    flex abs two xhfc: 0 235 20 200 0 220
    flex abs two hpx: 0 135 20 100 0 120
    flex abs two h400: 0 300 20 265 0 285
    flex abs two mhpx: 0 235 20 200 0 220
    flex abs two hst_mh: 0 325 20 290 0 310
    flex flow two hfc: 0 65 20 30 0 50
    flex flow two hmax: 0 65 20 30 0 50
    flex flow two hmin: 0 65 20 30 0 50
    flex flow two mhfc: 0 65 20 30 0 50
    flex flow two xhfc: 0 235 20 200 0 220
    flex flow two hpx: 0 135 20 100 0 120
    flex flow two h400: 0 300 20 265 0 285
    flex flow two mhpx: 0 235 20 200 0 220
    flex flow two hst_mh: 0 325 20 290 0 310
    grid static two h: 0 300 20 265 0 285
    grid static two mh: 0 300 20 265 0 285
    grid static two mhh: 0 300 20 265 0 285
    grid static two hxh: 0 235 20 200 0 220
    grid static two h400: 0 300 20 265 0 285
    block static two h: 0 300 20 265 0 285
    block static two mh: 0 300 20 265 0 285
    block static two mhh: 0 300 20 265 0 285
    block static two hxh: 0 235 20 200 0 220
    block static two h400: 0 300 20 265 0 285
    flex static two h: 0 300 20 265 0 285
    flex static two mh: 0 300 20 265 0 285
    flex static two mhh: 0 300 20 265 0 285
    flex static two hxh: 0 235 20 200 0 220
    flex static two h400: 0 300 20 265 0 285
    column flow two h: 0 300 20 265 0 285
    column flow two mh: 0 300 20 265 0 285
    column flow two mhh: 0 300 20 265 0 285
    column flow two hxh: 0 200 20 165 0 185
    column flow two h400: 0 300 20 265 0 285
    column flow two hpx: 0 135 20 100 0 120
    column flow two hfc: 0 65 20 30 0 50
    column abs two h: 0 300 20 265 0 285
    column abs two mh: 0 300 20 265 0 285
    column abs two mhh: 0 300 20 265 0 285
    column abs two hxh: 0 235 20 200 0 220
    column abs two h400: 0 300 20 265 0 285
    column abs two hpx: 0 135 20 100 0 120
    column abs two hfc: 0 65 20 30 0 50
    column abs two mhpct: 0 335 20 300 0 320
    column static two h: 0 300 20 265 0 285
    column static two mh: 0 300 20 265 0 285
    column static two mhh: 0 300 20 265 0 285
    column static two hxh: 0 235 20 200 0 220
    column static two h400: 0 300 20 265 0 285
    column static two hpx: 0 135 20 100 0 120
    column static two hfc: 0 65 20 30 0 50
    column static two mhpct: 0 335 20 300 0 320
";

/// `[data-m=m]`'s top and height, relative to `[data-case]`.
fn top_and_height(doc: &RinchDocument, m: &str) -> (f32, f32) {
    let one = |sel: &str| {
        let found = query_selector(&doc.tree, sel);
        assert_eq!(found.len(), 1, "{sel}");
        found[0]
    };
    let pos = |id| rinch_dom::paint::compute_absolute_position(&doc.tree, id, 1.0);
    let id = one(&format!("[data-m={m}]"));
    let (_, case_y) = pos(one("[data-case]"));
    let (_, y) = pos(id);
    ((y - case_y) as f32, doc.tree.get(id).unwrap().layout.height)
}

/// One case's rinch numbers, in `CHROME`'s order.
fn measure(display: &str, position: &str, caps: &str, style: &str) -> Vec<f32> {
    let pos = match position {
        "abs" => "position:absolute;top:0;left:0;",
        "static" => "position:absolute;",
        "flow" => "",
        _ => panic!("no position {position}"),
    };
    let row = if style == "xh" { 400 } else { 30 };
    let mut n = 0;
    let caps = captions(caps)
        .replace("<caption ", "")
        .split("</caption>")
        .filter(|c| !c.is_empty())
        .fold(String::new(), |mut out, c| {
            out.push_str(&format!("<caption data-m=c{n} {c}</caption>"));
            n += 1;
            out
        });
    // `column` is a column flex container, which holds a length max height on the wrapper
    let display = if display == "column" {
        "flex;flex-direction:column"
    } else {
        display
    };
    let html = format!(
        "<div data-case style='position:relative;display:{display};width:200px;height:300px;align-items:start'>\
         <table data-m=t style='{pos}border-spacing:0;{}'>{caps}\
         <tr><td data-m=cell style='padding:0;height:{row}px;width:40px'></td></tr></table></div>",
        table_style(style)
    );
    let mut doc = RinchDocument::new();
    doc.load_css("body { margin: 0 }");
    let body = doc.body();
    doc.set_inner_html(body, &html);
    doc.resolve_layout(800.0, 600.0);
    let (ty, th) = top_and_height(&doc, "t");
    let (cy, ch) = top_and_height(&doc, "cell");
    let mut got = vec![ty, th, cy, ch];
    got.extend((0..n).map(|k| top_and_height(&doc, &format!("c{k}")).0));
    got
}

#[test]
fn a_tables_stretch_height_takes_its_captions_out_issue_3857() {
    let mut wrong = Vec::new();
    let mut cases = 0;
    for line in CHROME.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (case, numbers) = line.split_once(": ").unwrap();
        let mut key = case.split(' ');
        let mut next = || key.next().unwrap();
        let (display, position, caps, style) = (next(), next(), next(), next());
        let chrome: Vec<f32> = numbers.split(' ').map(|n| n.parse().unwrap()).collect();
        let got = measure(display, position, caps, style);
        cases += 1;
        let near =
            got.len() == chrome.len() && got.iter().zip(&chrome).all(|(g, c)| (g - c).abs() <= 0.5);
        if !near {
            wrong.push(format!("{case}: rinch {got:?}, Chrome {chrome:?}"));
        }
    }
    assert_eq!(cases, 344);
    assert!(
        wrong.is_empty(),
        "{} of {cases} cases differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// A table flexing beside a sibling in a column: a `stretch` min height that
/// holds it, or a `stretch` basis it shrinks from, is still its wrapper's.
#[test]
fn a_flexed_tables_stretch_height_is_its_wrappers_issue_3857() {
    // The table's style, its sibling's, and Chrome 159's table top and
    // height, cell top and height, and each caption's top
    let cases = [
        (
            "height:400px;min-height:stretch",
            "flex:0 1 100px",
            [0.0, 300.0, 20.0, 265.0, 0.0, 285.0],
        ),
        (
            "flex-grow:1;min-height:stretch",
            "flex:none;height:50px",
            [0.0, 300.0, 20.0, 265.0, 0.0, 285.0],
        ),
        (
            "height:stretch",
            "flex:0 0 100px",
            [0.0, 200.0, 20.0, 165.0, 0.0, 185.0],
        ),
        (
            "height:stretch;min-height:stretch",
            "flex:0 0 100px",
            [0.0, 300.0, 20.0, 265.0, 0.0, 285.0],
        ),
        (
            "height:400px;min-height:stretch",
            "display:none",
            [0.0, 300.0, 20.0, 265.0, 0.0, 285.0],
        ),
    ];
    for (style, sibling, chrome) in cases {
        let mut doc = RinchDocument::new();
        doc.load_css("body { margin: 0 }");
        let body = doc.body();
        doc.set_inner_html(
            body,
            &format!(
                "<div data-case style='position:relative;display:flex;flex-direction:column;width:200px;height:300px;align-items:start'>\
                 <table data-m=t style='border-spacing:0;{style}'>\
                 <caption data-m=c0 style='height:20px;padding:0'></caption>\
                 <caption data-m=c1 style='caption-side:bottom;height:15px;padding:0'></caption>\
                 <tr><td data-m=cell style='padding:0;height:30px;width:40px'></td></tr></table>\
                 <div style='width:10px;{sibling}'></div></div>"
            ),
        );
        doc.resolve_layout(800.0, 600.0);
        let (ty, th) = top_and_height(&doc, "t");
        let (cy, ch) = top_and_height(&doc, "cell");
        let caption = |m| top_and_height(&doc, m).0;
        let got = [ty, th, cy, ch, caption("c0"), caption("c1")];
        let near = got.iter().zip(&chrome).all(|(g, c)| (g - c).abs() <= 0.5);
        assert!(
            near,
            "{style} beside {sibling}: rinch {got:?}, Chrome {chrome:?}"
        );
    }
}
