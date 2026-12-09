//! #3234: a picture is kept at the size it is drawn at, not its file's.
//!
//! A photo drawn at half its size or less is drawn from a mipmap level of it
//! (#2456). Before #3234 the document's cache still held the file's full
//! pixels beside that level: a 4032x3024 photo drawn 776px wide held
//! 46.5 MiB for a picture that needs 2.9. Now the cache takes the level in
//! their place at the next layout, and decodes the file again if the picture
//! is later drawn larger.

use crate::support::locks::rinch_image_scheme_shared;
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_core::image::{ImageLoadResult, register_image_scheme, register_rgba};
use rinch_dom::RinchDocument;
use rinch_dom::image_cache::DecodedImage;
use rinch_dom::paint::skia_painter::TinySkiaPainter;
use rinch_dom::perf::Counter;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const VW: f32 = 500.0;
const VH: f32 = 500.0;

/// A `w` x `h` PNG whose pixels vary, so a wrong level or a wrong placement
/// shows in the painted pixels.
fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_fn(w, h, |x, y| {
        image::Rgba([(x * 7) as u8, (y * 5) as u8, ((x ^ y) * 3) as u8, 255])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn data_url(w: u32, h: u32) -> String {
    use base64::Engine;
    format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png(w, h))
    )
}

/// A document with one `<img src>` styled `img_css`.
fn doc_with_img(src: &str, img_css: &str) -> (RinchDocument, NodeId) {
    let mut doc = RinchDocument::new();
    doc.load_css("html, body { margin: 0; background: #fff; } img { display: block; }");
    let body = doc.body();
    let img = doc.create_element("img");
    doc.append_child(body, img);
    doc.set_attribute(img, "style", img_css);
    doc.set_attribute(img, "src", src);
    doc.resolve_layout(VW, VH);
    (doc, img)
}

/// Paint the document at `scale` (device pixels per CSS pixel) and answer
/// the pixels.
fn paint_at(doc: &mut RinchDocument, scale: f64) -> Vec<u8> {
    doc.resolve_layout(VW, VH);
    let (w, h) = (
        (f64::from(VW) * scale) as u32,
        (f64::from(VH) * scale) as u32,
    );
    let mut painter = TinySkiaPainter::new(w, h);
    painter.fill_white();
    let mut cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut painter,
        scale,
        (VW, VH),
        &mut doc.font_cx,
        &mut cx,
    );
    painter.pixels().to_vec()
}

fn paint(doc: &mut RinchDocument) -> Vec<u8> {
    paint_at(doc, 1.0)
}

/// Paint, then lay out (where the cache fits pictures to their draws), and
/// count `counter` over both.
fn paint_and_fit(doc: &mut RinchDocument, counter: Counter) -> u64 {
    doc.tree.perf.reset();
    paint(doc);
    doc.resolve_layout(VW, VH);
    doc.tree.perf.end_frame().get(counter)
}

fn held<'a>(doc: &'a RinchDocument, src: &str) -> &'a DecodedImage {
    doc.tree.image_cache.get(src).expect("decoded")
}

/// Lay out until `done` holds (loads run on background threads).
fn settle(doc: &mut RinchDocument, mut done: impl FnMut(&RinchDocument) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        doc.resolve_layout(VW, VH);
        if done(doc) {
            return true;
        }
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// An app's blob store as a scheme loader, counting the loads (each answer
/// is decoded, so this is the decode count).
struct Blobs {
    asked: AtomicUsize,
}

fn blobs(scheme: &str, bytes: Vec<u8>) -> Arc<Blobs> {
    let blobs = Arc::new(Blobs {
        asked: AtomicUsize::new(0),
    });
    let inner = blobs.clone();
    let bytes = Mutex::new(bytes);
    register_image_scheme(scheme, move |_src: &str| {
        inner.asked.fetch_add(1, Ordering::SeqCst);
        ImageLoadResult::Loaded(bytes.lock().unwrap().clone())
    });
    blobs
}

#[test]
fn a_picture_drawn_at_a_quarter_holds_that_level_and_draws_the_same() {
    let src = data_url(400, 400);
    let (mut doc, _) = doc_with_img(&src, "width: 100px; height: 100px");
    assert_eq!(held(&doc, &src).width, 400);
    let before = paint(&mut doc);

    doc.resolve_layout(VW, VH);
    let image = held(&doc, &src);
    assert_eq!((image.width, image.height), (100, 100), "level 2 held");
    assert_eq!(image.file_size(), (400, 400));
    let natural = image.natural();
    assert_eq!(
        (natural.width, natural.height),
        (Some(400.0), Some(400.0)),
        "layout still sees the file"
    );
    assert_eq!(image.level(), 2);

    // Drawn from the level it holds, as it was drawn from the same level
    // made for the draw before.
    assert!(before == paint(&mut doc), "the picture draws the same");
    // Settled: nothing more is noted, and nothing else changes.
    assert!(
        !doc.tree.has_deferred_minify(),
        "a settled picture owes nothing"
    );
    assert_eq!(paint_and_fit(&mut doc, Counter::ImageReductions), 0);
}

#[test]
fn the_file_s_pixels_are_freed_once_the_level_is_held() {
    let src = data_url(400, 400);
    let (mut doc, _) = doc_with_img(&src, "width: 100px; height: 100px");
    let file = Arc::downgrade(doc.tree.image_cache.get_shared(&src).unwrap());
    assert_eq!(paint_and_fit(&mut doc, Counter::ImageReductions), 1);
    assert!(file.upgrade().is_none(), "nothing holds the file's pixels");
}

#[test]
fn a_reduced_picture_drawn_larger_is_decoded_again() {
    let src = data_url(400, 400);
    let (mut doc, img) = doc_with_img(&src, "width: 100px; height: 100px");
    paint_and_fit(&mut doc, Counter::ImageReductions);
    assert_eq!(held(&doc, &src).width, 100);

    doc.set_attribute(img, "style", "width: 400px; height: 400px");
    assert_eq!(paint_and_fit(&mut doc, Counter::ImageRegrows), 1);
    let image = held(&doc, &src);
    assert_eq!((image.width, image.height, image.level()), (400, 400, 0));

    // It draws as a picture never reduced does.
    let (mut fresh, _) = doc_with_img(&src, "width: 400px; height: 400px");
    assert!(paint(&mut doc) == paint(&mut fresh));
}

#[test]
fn a_picture_drawn_at_two_sizes_by_turns_is_decoded_again_once() {
    let src = data_url(400, 400);
    let (mut doc, img) = doc_with_img(&src, "width: 100px; height: 100px");
    paint_and_fit(&mut doc, Counter::ImageReductions);
    doc.set_attribute(img, "style", "width: 400px; height: 400px");
    paint_and_fit(&mut doc, Counter::ImageRegrows);

    // Back to small: the size it grew for is its floor now.
    doc.set_attribute(img, "style", "width: 100px; height: 100px");
    for _ in 0..3 {
        assert_eq!(paint_and_fit(&mut doc, Counter::ImageReductions), 0);
        assert_eq!(held(&doc, &src).width, 400);
    }
    doc.set_attribute(img, "style", "width: 400px; height: 400px");
    assert_eq!(paint_and_fit(&mut doc, Counter::ImageRegrows), 0);
}

#[test]
fn a_hidpi_window_holds_the_level_its_device_pixels_need() {
    let src = data_url(400, 400);
    let (mut doc, _) = doc_with_img(&src, "width: 100px; height: 100px");
    paint_at(&mut doc, 2.0);
    doc.resolve_layout(VW, VH);
    // 100 CSS px at 2x is 200 device pixels: level 1, not level 2.
    let image = held(&doc, &src);
    assert_eq!((image.width, image.level()), (200, 1));
}

#[test]
fn a_pixelated_picture_keeps_the_file_s_pixels() {
    let src = data_url(400, 400);
    let (mut doc, _) = doc_with_img(
        &src,
        "width: 100px; height: 100px; image-rendering: pixelated",
    );
    assert_eq!(paint_and_fit(&mut doc, Counter::ImageReductions), 0);
    assert_eq!(held(&doc, &src).width, 400);
    assert!(!doc.tree.has_deferred_minify());
}

#[test]
fn a_reduced_picture_drawn_pixelated_gets_the_file_s_pixels_back() {
    // `pixelated` samples the file's own pixels at any size, so a level held
    // for an earlier smooth draw is not enough for it.
    let src = data_url(400, 400);
    let (mut doc, img) = doc_with_img(&src, "width: 100px; height: 100px");
    paint_and_fit(&mut doc, Counter::ImageReductions);
    assert_eq!(held(&doc, &src).width, 100);
    doc.set_attribute(
        img,
        "style",
        "width: 100px; height: 100px; image-rendering: pixelated",
    );
    assert_eq!(paint_and_fit(&mut doc, Counter::ImageRegrows), 1);
    assert_eq!(held(&doc, &src).width, 400);
}

#[test]
fn an_app_s_own_pixels_are_never_reduced() {
    let src = register_rgba("decode-size-3234", 400, 400, vec![90u8; 400 * 400 * 4]).unwrap();
    let (mut doc, _) = doc_with_img(&src, "width: 100px; height: 100px");
    assert_eq!(held(&doc, &src).width, 400);
    assert_eq!(paint_and_fit(&mut doc, Counter::ImageReductions), 0);
    assert_eq!(held(&doc, &src).width, 400);

    let mut pinned = RinchDocument::new();
    pinned.tree.image_cache.insert_decoded(
        "app-photo".into(),
        DecodedImage::new(vec![90u8; 400 * 400 * 4], 400, 400),
    );
    assert!(!held(&pinned, "app-photo").reducible());
}

#[test]
fn a_background_tile_drawn_small_holds_its_level() {
    let src = data_url(400, 400);
    let mut doc = RinchDocument::new();
    doc.load_css(&format!(
        "html, body {{ margin: 0; }} div {{ width: 200px; height: 100px; \
         background: url({src}) 0 0 / 100px 100px repeat-x; }}"
    ));
    let body = doc.body();
    let div = doc.create_element("div");
    doc.append_child(body, div);
    doc.resolve_layout(VW, VH);
    doc.request_background_image_loads();
    doc.resolve_layout(VW, VH);
    assert_eq!(held(&doc, &src).width, 400);
    let before = paint(&mut doc);

    doc.resolve_layout(VW, VH);
    assert_eq!(held(&doc, &src).width, 100, "the tile's level held");
    // The tile is still the file's size scaled to 100px, not the level's
    // pixels at 1x.
    assert!(before == paint(&mut doc), "the tiles draw the same");
}

#[test]
fn a_loaded_picture_grows_through_its_loader_and_documents_share_its_level() {
    let _shared = rinch_image_scheme_shared();
    let store = blobs("decode-size-3234", png(400, 400));
    let src = "decode-size-3234://photo";

    let (mut a, img_a) = doc_with_img(src, "width: 100px; height: 100px");
    assert!(settle(&mut a, |d| d.tree.image_cache.get(src).is_some()));
    paint(&mut a);
    a.resolve_layout(VW, VH);
    assert_eq!(held(&a, src).width, 100);

    // A second document drawing it small takes the level the store kept,
    // with no load: the file's pixels are gone, the level is not.
    let (mut b, _) = doc_with_img(src, "width: 100px; height: 100px");
    assert!(settle(&mut b, |d| d.tree.image_cache.get(src).is_some()));
    assert_eq!(store.asked.load(Ordering::SeqCst), 1);
    assert!(
        std::ptr::eq(held(&a, src), held(&b, src)),
        "one level shared"
    );

    // Drawn larger in one: its loader decodes the file again for it.
    a.set_attribute(img_a, "style", "width: 400px; height: 400px");
    paint(&mut a);
    assert!(settle(&mut a, |d| d
        .tree
        .image_cache
        .get(src)
        .is_some_and(|i| i.width == 400)));
    assert_eq!(store.asked.load(Ordering::SeqCst), 2);
    assert_eq!(held(&b, src).width, 100, "the other keeps its level");
}

#[test]
fn a_regrow_answered_larger_than_its_floor_is_reduced_to_the_floor() {
    // A `data:` regrow decodes the whole file, larger than the level it was
    // for. Drawn small again before the large draw paints, the picture is
    // held at its floor (the size it grew for), made from the file's pixels:
    // not kept whole, and not noted again at every paint (#3245 review).
    let src = data_url(400, 400);
    let (mut doc, img) = doc_with_img(&src, "width: 100px; height: 100px");
    paint_and_fit(&mut doc, Counter::ImageReductions);
    doc.set_attribute(img, "style", "width: 200px; height: 200px");
    assert_eq!(paint_and_fit(&mut doc, Counter::ImageRegrows), 1);
    assert_eq!(held(&doc, &src).level(), 0, "the whole file came back");

    doc.set_attribute(img, "style", "width: 100px; height: 100px");
    assert_eq!(paint_and_fit(&mut doc, Counter::ImageReductions), 1);
    let image = held(&doc, &src);
    assert_eq!((image.width, image.level()), (200, 1), "held at its floor");

    // Settled: a draw notes nothing, and nothing changes again.
    for _ in 0..3 {
        paint(&mut doc);
        assert!(!doc.tree.image_cache.has_noted_draws());
        assert_eq!(paint_and_fit(&mut doc, Counter::ImageReductions), 0);
    }
    // It draws as a picture never reduced does.
    let (mut fresh, _) = doc_with_img(&src, "width: 100px; height: 100px");
    assert!(paint(&mut doc) == paint(&mut fresh));
}

#[test]
fn a_regrow_in_flight_is_not_noted_again() {
    let _shared = rinch_image_scheme_shared();
    let store = blobs("decode-size-3234-inflight", png(400, 400));
    let src = "decode-size-3234-inflight://photo";
    let (mut doc, img) = doc_with_img(src, "width: 100px; height: 100px");
    assert!(settle(&mut doc, |d| d.tree.image_cache.get(src).is_some()));
    paint_and_fit(&mut doc, Counter::ImageReductions);
    assert_eq!(held(&doc, src).width, 100);

    doc.set_attribute(img, "style", "width: 400px; height: 400px");
    assert_eq!(paint_and_fit(&mut doc, Counter::ImageRegrows), 1);
    // Its answer is taken in at a layout: until then the load is in flight,
    // and a draw of the level held notes nothing.
    paint(&mut doc);
    assert!(!doc.tree.image_cache.has_noted_draws());
    assert!(settle(&mut doc, |d| d
        .tree
        .image_cache
        .get(src)
        .is_some_and(|i| i.width == 400)));
    assert_eq!(store.asked.load(Ordering::SeqCst), 2);
}

#[test]
fn a_failed_regrow_is_not_asked_for_again_at_every_paint() {
    let _shared = rinch_image_scheme_shared();
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = asked.clone();
    let bytes = png(400, 400);
    // A blob store that answers once: offline after the first load.
    register_image_scheme("decode-size-3234-once", move |_src: &str| {
        if counted.fetch_add(1, Ordering::SeqCst) == 0 {
            ImageLoadResult::Loaded(bytes.clone())
        } else {
            ImageLoadResult::Failed("offline".to_string())
        }
    });
    let src = "decode-size-3234-once://photo";
    let (mut doc, img) = doc_with_img(src, "width: 100px; height: 100px");
    assert!(settle(&mut doc, |d| d.tree.image_cache.get(src).is_some()));
    paint_and_fit(&mut doc, Counter::ImageReductions);

    let taken = doc.tree.image_cache.answers_taken();
    doc.set_attribute(img, "style", "width: 400px; height: 400px");
    assert_eq!(paint_and_fit(&mut doc, Counter::ImageRegrows), 1);
    // The failed answer taken in: no load of it is out any more.
    assert!(settle(&mut doc, |d| d.tree.image_cache.answers_taken()
        == taken + 1));
    assert_eq!(asked.load(Ordering::SeqCst), 2);
    assert_eq!(held(&doc, src).width, 100, "the level held stays on screen");

    for _ in 0..3 {
        paint(&mut doc);
        assert!(!doc.tree.image_cache.has_noted_draws());
        assert_eq!(paint_and_fit(&mut doc, Counter::ImageRegrows), 0);
    }
    assert_eq!(
        asked.load(Ordering::SeqCst),
        2,
        "the loader is not asked again"
    );
}

#[test]
fn a_floor_level_the_budget_refuses_is_made_on_a_later_frame() {
    // As `a_regrow_answered_larger_than_its_floor_is_reduced_to_the_floor`,
    // with a minify budget too small for both the draw's copy and the
    // floor's in one frame: the fit waits, its users repaint, and the next
    // frame makes it.
    let src = data_url(400, 400);
    let (mut doc, img) = doc_with_img(&src, "width: 100px; height: 100px");
    paint_and_fit(&mut doc, Counter::ImageReductions);
    doc.set_attribute(img, "style", "width: 200px; height: 200px");
    assert_eq!(paint_and_fit(&mut doc, Counter::ImageRegrows), 1);

    // Each copy filters the 400x400 file: one fits a frame, two do not.
    let _budget = rinch_dom::image_minify::test_work_budget(200_000);
    doc.set_attribute(img, "style", "width: 100px; height: 100px");
    doc.resolve_layout(VW, VH);
    // What the host takes each frame: only the fit marks it again.
    doc.take_dirty_nodes();
    assert_eq!(paint_and_fit(&mut doc, Counter::ImageReductions), 0);
    assert_eq!(held(&doc, &src).level(), 0, "refused: not made yet");
    assert!(
        doc.tree.invalidation.dirty_nodes.contains(&img.0),
        "its users repaint, so an idle host paints again"
    );

    assert_eq!(paint_and_fit(&mut doc, Counter::ImageReductions), 1);
    let image = held(&doc, &src);
    assert_eq!((image.width, image.level()), (200, 1));
    paint(&mut doc);
    assert!(!doc.tree.image_cache.has_noted_draws());
}
