//! An app's `release_unused_images` (`image_cache::retention`, "When the app
//! asks"): the next layout drops every cached picture no node uses, with no
//! grace period and no budget.
//!
//! Without it a notes app moving to a note with no pictures kept what the
//! last notes showed: under the release floor nothing sweeps, and a sweep
//! keeps up to the budget. These tests use `RinchDocument::release_unused_images`,
//! the one-document form: the process-wide call would reach every other
//! test's document in this program and sweep it too.
//!
//! Every source here is unique to its test, and each document has a loader of
//! its own, so no other test's document can hold one of these pictures.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_core::image::{ImageLoadResult, ImageLoader};
use rinch_dom::RinchDocument;
use rinch_dom::image_cache::{DecodedImage, has_pending};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

/// A loader answering `<prefix>:<w>x<h>:<n>` with `w` x `h` decoded pixels.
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

/// Lay out until every source in `srcs` is in the cache, then once more.
fn settle(doc: &mut RinchDocument, srcs: &[&str]) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        doc.resolve_layout(800.0, 600.0);
        if srcs.iter().all(|s| doc.tree.image_cache.get(s).is_some()) {
            doc.resolve_layout(800.0, 600.0);
            return;
        }
        assert!(Instant::now() < deadline, "pictures never arrived");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A `<div>` of `<img>`s, one per source, appended to the body.
fn page(doc: &mut RinchDocument, srcs: &[&str]) -> NodeId {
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

fn weak(doc: &RinchDocument, src: &str) -> Weak<DecodedImage> {
    Arc::downgrade(doc.tree.image_cache.get_shared(src).expect("decoded"))
}

/// A note of three 1 MiB pictures, left for a note showing only one picture
/// the two share: under the release floor no sweep comes, so all three stay.
/// Asked, the next layout drops the two no node uses and keeps the shared
/// one, the very picture it was.
#[test]
fn asked_the_next_layout_drops_every_picture_no_node_uses() {
    let mut doc = new_doc();
    let (a, b, shared) = (
        "release-now:512x512:a",
        "release-now:512x512:b",
        "release-now:512x512:shared",
    );
    let first = page(&mut doc, &[a, b, shared]);
    settle(&mut doc, &[a, b, shared]);
    let (wa, wb) = (weak(&doc, a), weak(&doc, b));
    let kept = doc.tree.image_cache.get_shared(shared).unwrap().clone();

    doc.discard_node(first);
    page(&mut doc, &[shared]);
    doc.resolve_layout(800.0, 600.0);
    doc.resolve_layout(800.0, 600.0);
    assert!(
        wa.upgrade().is_some() && wb.upgrade().is_some(),
        "under the release floor the rules keep them"
    );
    let sweeps = doc.tree.image_cache.sweeps();

    doc.release_unused_images();
    assert!(
        has_pending(doc.doc_key()),
        "a frame loop that lays out only when something is pending comes round"
    );
    doc.resolve_layout(800.0, 600.0);
    assert!(!has_pending(doc.doc_key()), "acted on once");
    assert_eq!(doc.tree.image_cache.sweeps(), sweeps + 1);
    assert!(
        wa.upgrade().is_none() && wb.upgrade().is_none(),
        "the pictures no node uses are freed at once, with no grace period"
    );
    assert!(Arc::ptr_eq(
        &kept,
        doc.tree.image_cache.get_shared(shared).unwrap()
    ));
    assert_eq!(doc.tree.image_cache.idle_bytes(), 0);
    assert_eq!(doc.tree.image_cache.decoded_bytes(), 512 * 512 * 4);

    // Nothing more is asked: the next layout does not sweep.
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(doc.tree.image_cache.sweeps(), sweeps + 1);
}

/// A node taken out with `remove` is alive and may be put back, so its
/// picture is kept; a picture the app inserted itself is kept too (nothing
/// says a loader can answer for it).
#[test]
fn a_removed_node_and_an_inserted_picture_keep_their_pictures() {
    let mut doc = new_doc();
    let held = "release-now:256x256:held";
    let first = page(&mut doc, &[held]);
    settle(&mut doc, &[held]);
    let pinned = "release-now-app-inserted";
    doc.tree
        .image_cache
        .insert_decoded(pinned.to_string(), DecodedImage::new(vec![0u8; 64], 4, 4));
    let wheld = weak(&doc, held);

    doc.remove_node(first);
    doc.release_unused_images();
    doc.resolve_layout(800.0, 600.0);
    assert!(wheld.upgrade().is_some(), "the removed node may come back");
    assert!(doc.tree.image_cache.get_shared(pinned).is_some());

    doc.discard_node(first);
    doc.release_unused_images();
    doc.resolve_layout(800.0, 600.0);
    assert!(wheld.upgrade().is_none(), "discarded, it goes");
    assert!(doc.tree.image_cache.get_shared(pinned).is_some());
}
