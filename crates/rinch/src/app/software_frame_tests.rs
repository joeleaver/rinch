//! The software frame paints scattered damage as separate rects, a pass per
//! rect, and the result is the full repaint's, pixel for pixel (#3312).
//!
//! A dashboard's steady frame changes a few small things far apart. With the
//! old cap of 8 rects they merged into boxes spanning the gaps, and the frame
//! went full; one clip over their union also made every clipped tile do mask
//! work over its whole box. Now each rect is cleared and painted alone.

use super::super::pixels_log::PixelRect;
use super::*;
use crate::app::RenderScope;
use rinch_core::dom::NodeHandle;
use rinch_dom::perf::{Counter, FrameStats};
use std::cell::RefCell;
use std::rc::Rc;

const SIZE: (u32, u32) = (1000, 820);
const COLS: usize = 10;
const ROWS: usize = 10;

const CSS: &str = "
    body { margin: 0; }
    .grid { display: flex; flex-wrap: wrap; gap: 10px; padding: 5px;
            width: 1000px; }
    .tile { width: 88px; height: 68px; overflow: hidden; border-radius: 9px;
            border: 1px solid rgb(90, 90, 120); background: rgb(240, 244, 250);
            font-size: 12px; line-height: 16px; color: rgb(20, 20, 40); }
    .bar { margin: 4px; height: 12px; border-radius: 6px;
           background: rgb(40, 120, 220); }
    .dot { position: relative; left: 70px; top: -30px; width: 30px;
           height: 30px; border-radius: 15px; background: rgb(220, 80, 40); }
";

/// A grid of clipped, rounded tiles, each with a label, a bar and a dot that
/// pokes past the tile's edge (clipped away). Returns the app and the bars.
fn mount() -> (RinchApp, Vec<NodeHandle>) {
    let bars: Rc<RefCell<Vec<NodeHandle>>> = Rc::default();
    let out = bars.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let grid = scope.create_element("div");
        grid.set_attribute("class", "grid");
        let style = scope.create_element("style");
        let css = scope.create_text(CSS);
        style.append_child(&css);
        grid.append_child(&style);
        for i in 0..COLS * ROWS {
            let tile = scope.create_element("div");
            tile.set_attribute("class", "tile");
            let label = scope.create_text(&format!("Metric {i}"));
            tile.append_child(&label);
            let bar = scope.create_element("div");
            bar.set_attribute("class", "bar");
            bar.set_style("width", &format!("{}px", 20 + i % 5 * 10));
            tile.append_child(&bar);
            let dot = scope.create_element("div");
            dot.set_attribute("class", "dot");
            tile.append_child(&dot);
            grid.append_child(&tile);
            out.borrow_mut().push(bar);
        }
        grid
    });
    app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
    for _ in 0..3 {
        frame(&mut app);
    }
    let bars = bars.borrow().clone();
    (app, bars)
}

fn frame(app: &mut RinchApp) -> (Vec<u8>, FrameStats) {
    app.resolve_and_repaint(SIZE.0 as f32, SIZE.1 as f32);
    let px = app.build_pixels(1.0, SIZE, false).0.to_vec();
    (px, app.end_perf_frame().expect("mounted"))
}

fn full_frame(app: &mut RinchApp) -> Vec<u8> {
    app.scene_dirty = true;
    app.has_previous_frame = false;
    let px = app.build_pixels(1.0, SIZE, false).0.to_vec();
    let _ = app.end_perf_frame();
    px
}

/// How many pixels differ between `a` and `b` at all.
fn differing(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(p, q)| p != q)
        .count()
}

/// One tile on each row changes its bar, three columns along from the row
/// above's: 10 changes, more than the GPU's cap of 8, far enough apart that
/// no two are cheaper as one rect. The frame is partial, paints one rect per
/// bar, and matches a from-scratch frame exactly.
#[test]
fn scattered_damage_paints_each_rect_and_matches_the_full_repaint() {
    let (mut app, bars) = mount();
    let before = full_frame(&mut app);
    let changed: Vec<usize> = (0..ROWS).map(|r| r * COLS + r * 3 % COLS).collect();
    for &i in &changed {
        bars[i].set_style("width", "64px");
    }
    let generation = app.pixels_generation();
    let (inc, stats) = frame(&mut app);

    assert_eq!(stats.get(Counter::RepaintFull), 0, "{stats:?}");
    assert_eq!(stats.get(Counter::RepaintPartial), 1, "{stats:?}");
    assert_eq!(
        stats.get(Counter::DamageRects),
        changed.len() as u64,
        "{stats:?}"
    );
    assert!(
        stats.get(Counter::RepaintedPx) < (SIZE.0 * SIZE.1) as u64 / 20,
        "ten bars repaint ten bars: {stats:?}"
    );
    assert!(
        differing(&before, &inc) > 0,
        "positive control: the bars grew"
    );
    let full = full_frame(&mut app);
    assert_eq!(differing(&inc, &full), 0, "partial frame != full repaint");

    // The present is told exactly those rects.
    let rects = app
        .pixels_log
        .since(generation, generation + 1)
        .expect("a partial frame names its rects");
    assert_eq!(rects.len(), changed.len());
}

/// A frame that changed nothing it shows moves no generation, and a full
/// repaint is logged as full.
#[test]
fn the_log_names_a_full_repaint_as_full() {
    let (mut app, _) = mount();
    let g = app.pixels_generation();
    let _ = full_frame(&mut app);
    assert_eq!(app.pixels_generation(), g + 1);
    assert_eq!(app.pixels_log.since(g, g + 1), None);
    let _ = frame(&mut app);
    assert_eq!(app.pixels_generation(), g + 1, "nothing changed");
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> peniko::kurbo::Rect {
    peniko::kurbo::Rect::new(x0, y0, x1, y1)
}

fn px(x0: u32, y0: u32, x1: u32, y1: u32) -> PixelRect {
    PixelRect::new(x0, y0, x1, y1).unwrap()
}

/// The strips past the document's edge are named when a painted rect reaches
/// the last column or row the document covers, since `cover_surface_edges`
/// copies those into them; an overlay is named once, and clamped.
#[test]
fn changed_rects_name_the_edge_strips_a_damaged_edge_copies_into() {
    let buffer = (100, 60);
    let cover = Some((99, 58));
    // Reaches column 98, the last covered: the right strip changes.
    let got = RinchApp::changed_rects(
        &[rect(90.0, 10.0, 99.0, 20.0)],
        [].into_iter(),
        cover,
        buffer,
    );
    assert_eq!(got, vec![px(90, 10, 99, 20), px(99, 0, 100, 60)]);
    // Reaches row 57: the bottom strip.
    let got = RinchApp::changed_rects(
        &[rect(0.0, 50.0, 10.0, 58.0)],
        [].into_iter(),
        cover,
        buffer,
    );
    assert_eq!(got, vec![px(0, 50, 10, 58), px(0, 58, 100, 60)]);
    // Inside: no strip. An overlay already in the damage is not repeated; one
    // past the buffer is clamped.
    let got = RinchApp::changed_rects(
        &[rect(10.0, 10.0, 20.0, 20.0)],
        [rect(10.0, 10.0, 20.0, 20.0), rect(95.0, 55.0, 130.0, 90.0)].into_iter(),
        cover,
        buffer,
    );
    assert_eq!(got, vec![px(10, 10, 20, 20), px(95, 55, 100, 60)]);
    // An overlay drawn with nothing painted names no strip.
    let got = RinchApp::changed_rects(&[], [rect(95.0, 0.0, 100.0, 5.0)].into_iter(), None, buffer);
    assert_eq!(got, vec![px(95, 0, 100, 5)]);
}

/// End to end, the property presenting by buffer age rests on: a swap chain of
/// three buffers, each handed out in turn and copied only the rects the log
/// names since the frame it last showed, holds every frame exactly. Each frame
/// changes bars no frame before it changed, so a rect left out of the log, or a
/// buffer copied too little, leaves an old bar behind.
#[cfg(feature = "windowing")]
#[test]
fn a_swap_chain_presented_by_buffer_age_shows_every_frame() {
    use crate::shell::softbuffer_renderer::damage::{
        Changes, copy_into, note_presented, rects_to_copy,
    };
    use std::collections::VecDeque;

    const BUFFERS: usize = 3;
    let (w, h) = (SIZE.0 as usize, SIZE.1 as usize);
    let expected = |px: &[u8]| -> Vec<softbuffer::Pixel> {
        let mut out = vec![softbuffer::Pixel::default(); w * h];
        copy_into(&mut out, w, px, SIZE, None, false);
        out
    };

    let (mut app, bars) = mount();
    let (first, _) = frame(&mut app);
    // Every buffer starts unknown (age 0); `shown[i]` is the present count at
    // which buffer `i` was last shown, as softbuffer counts its age.
    let mut buffers = vec![vec![softbuffer::Pixel::default(); w * h]; BUFFERS];
    let mut shown: [Option<usize>; BUFFERS] = [None; BUFFERS];
    let mut presented = VecDeque::new();
    let mut presents = 0usize;
    let mut partial_copies = 0;
    let mut present = |app: &RinchApp, px: &[u8], partial_copies: &mut usize| {
        let i = presents % BUFFERS;
        let age = shown[i].map_or(0, |at| (presents - at) as u8);
        let changes = Changes::Frame {
            generation: app.pixels_generation(),
            log: &app.pixels_log,
        };
        let rects = rects_to_copy(age, &presented, &changes);
        *partial_copies += usize::from(rects.is_some());
        copy_into(&mut buffers[i], w, px, SIZE, rects.as_deref(), false);
        note_presented(&mut presented, &changes);
        shown[i] = Some(presents);
        presents += 1;
        assert!(
            buffers[i] == expected(px),
            "buffer {i} (age {age}) differs from frame {presents}"
        );
    };
    present(&app, &first, &mut partial_copies);

    // Seven frames of scattered changes, each to tiles not touched before.
    for step in 0..7usize {
        for r in (0..ROWS).filter(|r| (r + step) % 3 == 0) {
            let i = r * COLS + (r * 7 + step * 3) % COLS;
            bars[i].set_style("width", &format!("{}px", 20 + step * 9));
        }
        let (px, stats) = frame(&mut app);
        assert_eq!(stats.get(Counter::RepaintPartial), 1, "{stats:?}");
        present(&app, &px, &mut partial_copies);
    }
    // Positive control: past the first lap, buffers were copied in part.
    assert!(partial_copies >= 5, "only {partial_copies} partial copies");
}
