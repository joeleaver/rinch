//! A document's image cache lets go of the pictures no node uses any more
//! (`image_cache::retention`).
//!
//! Before, an entry stayed for the document's life: an app paging through
//! pictures (an image viewer, a mail client's reading pane, thumbnails) kept
//! every picture it had shown, decoded. These tests page through pictures and
//! pin that the cache stays bounded and the old pictures are freed, and that
//! a picture some node still uses (detached but alive, `display: none`, a
//! background), one the app put there itself, and one a view toggled away
//! and back used at the sweep before, are kept.
//!
//! Every source here is unique to its test, and each document has a loader of
//! its own, so no other test's document can hold one of these pictures.

#![cfg(feature = "software-renderer")]

use base64::Engine as _;
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_core::image::{ImageLoadResult, ImageLoader};
use rinch_dom::RinchDocument;
use rinch_dom::image_cache::{
    DecodedImage, SWEEP_FLOOR_BYTES, SWEEP_FLOOR_ENTRIES, shared_store_has_slot,
};
use rinch_dom::perf::Counter;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// A loader answering `<prefix>:<w>x<h>:<n>` with `w` x `h` decoded pixels,
/// as an app's loader of already-decoded pictures does.
fn sized_loader() -> Arc<dyn ImageLoader> {
    Arc::new(|src: &str| {
        let mut parts = src.split(':');
        let (_, size) = (parts.next(), parts.next().unwrap_or("1x1"));
        let (w, h) = size.split_once('x').unwrap_or(("1", "1"));
        let (w, h): (u32, u32) = (w.parse().unwrap_or(1), h.parse().unwrap_or(1));
        let rgba: Arc<[u8]> = vec![200u8; (w * h * 4) as usize].into();
        ImageLoadResult::Decoded {
            width: w,
            height: h,
            rgba,
        }
    })
}

fn new_doc() -> RinchDocument {
    let mut doc = RinchDocument::new();
    doc.tree.image_loader = Some(sized_loader());
    doc.load_css("html, body { margin: 0; } img { display: block; }");
    doc
}

/// [`new_doc`] whose loader also records every source it is asked for.
fn recording_doc() -> (RinchDocument, Arc<Mutex<Vec<String>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let inner = sized_loader();
    let log = asked.clone();
    let mut doc = new_doc();
    doc.tree.image_loader = Some(Arc::new(move |src: &str| {
        log.lock().unwrap().push(src.to_string());
        inner.load(src)
    }));
    (doc, asked)
}

/// The most entries (or bytes) a cache holds whose sweeps each need `n`
/// (the pictures in use), with sweeps brought on by growth `floor` or `2 n`:
/// `2 T + 3 n` (`image_cache::retention`'s module docs).
fn bound(floor: usize, n: usize) -> usize {
    2 * floor.max(2 * n) + 3 * n
}

/// Lay out until no load is outstanding for the sources the page names.
fn settle(doc: &mut RinchDocument, srcs: &[String]) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        doc.resolve_layout(800.0, 600.0);
        if srcs.iter().all(|s| doc.tree.image_cache.get(s).is_some()) {
            // One more layout: a sweep runs after the drain that took the
            // last answer in.
            doc.resolve_layout(800.0, 600.0);
            return;
        }
        assert!(Instant::now() < deadline, "pictures never arrived");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A container of `<img>`s, one per source, appended to the body.
fn page(doc: &mut RinchDocument, srcs: &[String]) -> NodeId {
    let body = doc.body();
    let page = doc.create_element("div");
    doc.append_child(body, page);
    for src in srcs {
        let img = doc.create_element("img");
        doc.append_child(page, img);
        doc.set_attribute(img, "src", src);
    }
    page
}

fn srcs(prefix: &str, size: &str, page: usize, n: usize) -> Vec<String> {
    (0..n)
        .map(|i| format!("{prefix}:{size}:{page}-{i}"))
        .collect()
}

fn weak(doc: &RinchDocument, src: &str) -> Weak<DecodedImage> {
    Arc::downgrade(doc.tree.image_cache.get_shared(src).expect("decoded"))
}

/// Twelve small pictures a page, thirty pages, each page discarded for the
/// next: the cache holds no more than the bound the pictures in use set
/// (164 entries), and the first page's pictures are freed. Without the sweep
/// it held all 360.
#[test]
fn paging_through_pictures_keeps_the_entries_bounded_and_frees_the_old() {
    let mut doc = new_doc();
    let mut first: Vec<Weak<DecodedImage>> = Vec::new();
    let mut previous: Option<NodeId> = None;
    let mut most = 0;
    for p in 0..30 {
        if let Some(old) = previous.take() {
            doc.discard_node(old);
        }
        let names = srcs("ret-count", "8x8", p, 12);
        previous = Some(page(&mut doc, &names));
        settle(&mut doc, &names);
        if p == 0 {
            first = names.iter().map(|s| weak(&doc, s)).collect();
        }
        most = most.max(doc.tree.image_cache.entry_count());
    }
    assert!(
        most <= bound(SWEEP_FLOOR_ENTRIES, 12),
        "the cache held {most} entries at most; 12 are in use"
    );
    assert!(doc.tree.image_cache.sweeps() > 1);
    assert!(doc.tree.image_cache.evictions() >= 12 * 10);
    assert!(
        first.iter().all(|w| w.upgrade().is_none()),
        "the first page's pictures are freed"
    );
    assert!(
        srcs("ret-count", "8x8", 0, 12)
            .iter()
            .all(|s| !doc.tree.image_cache.contains(s) && !shared_store_has_slot(s)),
        "no key of theirs is left in the cache or the shared store"
    );
}

/// Large pictures (2 MiB each, 8 MiB a page), thirty pages (240 MiB): the
/// bytes rule sweeps well before the entry floor is reached, and the cache
/// holds no more than the bound (88 MiB).
#[test]
fn paging_through_large_pictures_keeps_the_bytes_bounded() {
    let mut doc = new_doc();
    let mut previous: Option<NodeId> = None;
    let page_bytes = 4 * 1024 * 512 * 4;
    let mut most = 0;
    for p in 0..30 {
        if let Some(old) = previous.take() {
            doc.discard_node(old);
        }
        let names = srcs("ret-bytes", "1024x512", p, 4);
        previous = Some(page(&mut doc, &names));
        settle(&mut doc, &names);
        most = most.max(doc.tree.image_cache.decoded_bytes());
    }
    assert!(
        most <= bound(SWEEP_FLOOR_BYTES, page_bytes),
        "the cache held {most} bytes at most"
    );
    assert!(doc.tree.image_cache.sweeps() > 1);
}

/// A picture some node still uses is kept through the sweeps: an `<img>`
/// taken out with `remove_node` (alive, may be put back), a `display: none`
/// one, and a `background-image`. One no node uses any more is dropped, and
/// when an element names it again it loads again and is drawn.
#[test]
fn a_used_picture_is_kept_and_a_dropped_one_loads_again() {
    let mut doc = new_doc();
    let body = doc.body();
    let detached = "ret-kept:4x4:detached".to_string();
    let hidden = "ret-kept:4x4:hidden".to_string();
    let background = "ret-kept:4x4:background".to_string();
    let gone = "ret-kept:6x5:gone".to_string();

    let held = doc.create_element("img");
    doc.append_child(body, held);
    doc.set_attribute(held, "src", &detached);
    let none = doc.create_element("img");
    doc.append_child(body, none);
    doc.set_attribute(none, "style", "display: none");
    doc.set_attribute(none, "src", &hidden);
    let bg = doc.create_element("div");
    doc.append_child(body, bg);
    doc.set_attribute(
        bg,
        "style",
        &format!("width: 10px; height: 10px; background-image: url({background})"),
    );
    let first = page(&mut doc, std::slice::from_ref(&gone));
    settle(
        &mut doc,
        &[
            detached.clone(),
            hidden.clone(),
            background.clone(),
            gone.clone(),
        ],
    );
    let kept: Vec<(String, Weak<DecodedImage>)> = [&detached, &hidden, &background]
        .into_iter()
        .map(|s| (s.clone(), weak(&doc, s)))
        .collect();
    let gone_weak = weak(&doc, &gone);
    doc.remove_node(held);
    doc.discard_node(first);

    let mut previous: Option<NodeId> = None;
    for p in 0..24 {
        if let Some(old) = previous.take() {
            doc.discard_node(old);
        }
        let names = srcs("ret-kept", "4x4", p, 12);
        previous = Some(page(&mut doc, &names));
        settle(&mut doc, &names);
    }
    assert!(doc.tree.image_cache.sweeps() > 1, "the churn swept");
    for (src, weak) in &kept {
        let now = doc.tree.image_cache.get_shared(src).expect("still cached");
        assert!(
            Arc::ptr_eq(now, &weak.upgrade().expect("alive")),
            "{src} kept the very picture it had"
        );
    }
    assert!(!doc.tree.image_cache.contains(&gone), "unused: dropped");
    assert!(gone_weak.upgrade().is_none(), "and freed");

    // Named again: loaded again, sized and painted.
    let img = doc.create_element("img");
    doc.append_child(body, img);
    doc.set_attribute(img, "src", &gone);
    settle(&mut doc, std::slice::from_ref(&gone));
    let n = doc.tree.nodes.get(img.0).unwrap();
    assert_eq!((n.layout.width, n.layout.height), (6.0, 5.0));
    let before = doc.tree.perf.frame().get(Counter::ImageDraws);
    paint(&mut doc);
    assert!(doc.tree.perf.frame().get(Counter::ImageDraws) > before);
}

fn paint(doc: &mut RinchDocument) {
    doc.resolve_layout(800.0, 600.0);
    let mut painter = rinch_dom::paint::skia_painter::TinySkiaPainter::new(800, 600);
    painter.fill_white();
    let mut cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut painter,
        1.0,
        (800.0, 600.0),
        &mut doc.font_cx,
        &mut cx,
    );
}

/// A noisy `w` x `h` PNG as a `data:` URL: a mail client's inlined `cid:`
/// picture, whose cache key is its whole payload.
fn data_url(w: u32, h: u32, seed: u32) -> String {
    let img = image::RgbaImage::from_fn(w, h, |x, y| {
        let v = (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503) ^ seed).to_le_bytes();
        image::Rgba([v[0], v[1], v[2], 255])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(out.into_inner())
    )
}

/// Postrinch's reading pane: each message's body replaced by the next with
/// `set_inner_html`, every picture a large `data:` URL. The pictures and
/// their keys go: the cache stays bounded, and a key the shared store had
/// for one (a reloaded `data:` picture goes through the store) is gone too.
///
/// The store's key is also dropped when any document in the process drops
/// (`purge_pending` buries every dead slot), and this program's other tests
/// drop documents meanwhile: so the store assertion never fails wrongly, but
/// a run can miss the sweep's own burial (`bury_released`) being broken.
#[test]
fn reading_messages_with_data_url_pictures_lets_their_keys_go() {
    let mut doc = new_doc();
    let body = doc.body();
    let pane = doc.create_element("div");
    doc.append_child(body, pane);
    let mut first: Vec<String> = Vec::new();
    let mut most = 0;
    for m in 0..100u32 {
        let pictures: Vec<String> = (0..3).map(|i| data_url(160, 120, m * 3 + i)).collect();
        assert!(pictures[0].len() > 50_000, "a large key");
        let html: String = pictures
            .iter()
            .map(|p| format!("<p>Message {m}</p><img src=\"{p}\">"))
            .collect();
        doc.set_inner_html(pane, &html);
        settle(&mut doc, &pictures);
        if m == 0 {
            // A reload puts the picture through the shared store, under its
            // whole `data:` URL: the positive control for the store's key.
            let before = weak(&doc, &pictures[0]);
            doc.reload_image(&pictures[0]);
            let deadline = Instant::now() + Duration::from_secs(20);
            while before.upgrade().is_some() {
                doc.resolve_layout(800.0, 600.0);
                assert!(Instant::now() < deadline, "the reload never landed");
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(shared_store_has_slot(&pictures[0]), "the reload's slot");
            first = pictures.clone();
        }
        most = most.max(doc.tree.image_cache.entry_count());
    }
    assert!(
        most <= bound(SWEEP_FLOOR_ENTRIES, 3),
        "held {most} entries at most of 300"
    );
    for src in &first {
        assert!(
            !doc.tree.image_cache.contains(src),
            "the cache's key is gone"
        );
        assert!(!shared_store_has_slot(src), "the store's key is gone");
    }
}

/// Pictures the app put in the cache itself (`insert_decoded`), for sources
/// no loader answers: a hundred thumbnails, shown ten at a time as a `for`
/// would, each ten discarded for the next, while other pictures load and the
/// cache is swept. Every thumbnail is there whenever it is shown again, and
/// the loader is never asked for one: dropped, it would have come back as a
/// broken image.
#[test]
fn a_picture_the_app_put_in_the_cache_is_never_dropped() {
    let (mut doc, asked) = recording_doc();
    let thumbs: Vec<String> = (0..100).map(|i| format!("thumb-2026:{i}")).collect();
    for src in &thumbs {
        doc.tree
            .image_cache
            .insert_decoded(src.clone(), DecodedImage::new(vec![90; 4 * 4 * 4], 4, 4));
    }
    let mut previous: Option<NodeId> = None;
    for step in 0..60 {
        if let Some(old) = previous.take() {
            doc.discard_node(old);
        }
        let shown = &thumbs[(step % 10) * 10..(step % 10) * 10 + 10];
        let loaded = srcs("ret-pinned", "4x4", step, 12);
        let names: Vec<String> = shown.iter().chain(&loaded).cloned().collect();
        previous = Some(page(&mut doc, &names));
        for src in shown {
            assert!(
                doc.tree.image_cache.get(src).is_some(),
                "{src} is in the cache when shown again (step {step})"
            );
        }
        settle(&mut doc, &names);
    }
    assert!(doc.tree.image_cache.sweeps() > 1, "the cache was swept");
    assert!(doc.tree.image_cache.evictions() > 0, "and let go of some");
    let asked = asked.lock().unwrap();
    assert!(
        !asked.iter().any(|s| s.starts_with("thumb-2026:")),
        "the loader was asked for a thumbnail: {asked:?}"
    );
}

/// A view toggled away and back (its nodes discarded, then made again, as an
/// `if` does) while one sweep runs finds its pictures still cached, and asks
/// the loader for none of them: the sweep that first finds an entry unused
/// only marks it idle. Away through a second sweep, they are dropped.
#[test]
fn a_view_toggled_away_and_back_keeps_its_pictures_through_one_sweep() {
    let (mut doc, asked) = recording_doc();
    let view = srcs("ret-grace", "4x4", 0, 8);
    let shown = page(&mut doc, &view);
    settle(&mut doc, &view);
    let first: Vec<Weak<DecodedImage>> = view.iter().map(|s| weak(&doc, s)).collect();
    doc.discard_node(shown);

    // Other pictures load, past one sweep and short of a second.
    let sweeps = doc.tree.image_cache.sweeps();
    let mut p = 1;
    while doc.tree.image_cache.sweeps() == sweeps {
        let names = srcs("ret-grace", "4x4", p, 12);
        let other = page(&mut doc, &names);
        settle(&mut doc, &names);
        doc.discard_node(other);
        p += 1;
    }
    assert_eq!(doc.tree.image_cache.sweeps(), sweeps + 1);

    // Back: the very pictures it had, with no load asked for.
    let asked_before = asked.lock().unwrap().len();
    let back = page(&mut doc, &view);
    for (src, was) in view.iter().zip(&first) {
        let now = doc.tree.image_cache.get_shared(src).expect("still cached");
        assert!(Arc::ptr_eq(now, &was.upgrade().expect("alive")), "{src}");
    }
    doc.resolve_layout(800.0, 600.0);
    let asked_after: Vec<String> = asked.lock().unwrap()[asked_before..].to_vec();
    assert!(
        !asked_after.iter().any(|s| view.contains(s)),
        "a picture of the view was loaded again: {asked_after:?}"
    );

    // Away through two sweeps: dropped and freed.
    doc.discard_node(back);
    let sweeps = doc.tree.image_cache.sweeps();
    while doc.tree.image_cache.sweeps() < sweeps + 2 {
        let names = srcs("ret-grace", "4x4", p, 12);
        let other = page(&mut doc, &names);
        settle(&mut doc, &names);
        doc.discard_node(other);
        p += 1;
    }
    assert!(view.iter().all(|s| !doc.tree.image_cache.contains(s)));
    assert!(first.iter().all(|w| w.upgrade().is_none()));
}
