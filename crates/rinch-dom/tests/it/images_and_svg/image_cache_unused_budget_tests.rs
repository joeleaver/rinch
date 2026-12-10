//! The pictures no node uses are held to a budget (`image_cache::retention`,
//! "Pictures let go of, within a budget").
//!
//! Sweeping on growth alone kept what a view had shown, decoded, until the
//! cache grew by its floor again (32 MiB or 64 entries): a notes app going
//! from note to note with a few photos each, or an app that showed a page of
//! pictures and then sat idle, held the last pages' pictures for as long as
//! nothing else loaded. Now nodes letting go of pictures (discarded, a `src`
//! rewritten or removed, a style that stops naming a `url()`) bring on a
//! sweep once the bytes let go of could put the unused ones over
//! `UNUSED_BUDGET_BYTES`, and the sweep drops the ones let go of longest ago
//! first. These tests pin that bound, that order, and that small pictures
//! let go of do not sweep each frame.
//!
//! Every source here is unique to its test, and each document has a loader of
//! its own, so no other test's document can hold one of these pictures.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_core::image::{ImageLoadResult, ImageLoader};
use rinch_dom::RinchDocument;
use rinch_dom::image_cache::{DecodedImage, RELEASE_FLOOR_BYTES, UNUSED_BUDGET_BYTES};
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
fn settle(doc: &mut RinchDocument, srcs: &[String]) {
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

/// An `<img>` showing `src`, appended to `parent`.
fn img(doc: &mut RinchDocument, parent: NodeId, src: &str) -> NodeId {
    let img = doc.create_element("img");
    doc.append_child(parent, img);
    doc.set_attribute(img, "src", src);
    img
}

/// A container of `<img>`s, one per source, appended to the body.
fn page(doc: &mut RinchDocument, srcs: &[String]) -> NodeId {
    let body = doc.body();
    let page = doc.create_element("div");
    doc.append_child(body, page);
    for src in srcs {
        img(doc, page, src);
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

const MIB: usize = 1 << 20;

/// A notes app moving from note to note, each note three 3 MiB photos
/// (9 MiB, under the growth floor): after every move the cache holds the
/// note shown and at most the budget besides. Growth alone let it reach the
/// note shown plus about 64 MiB before a sweep.
#[test]
fn moving_from_note_to_note_holds_the_unused_pictures_to_the_budget() {
    let mut doc = new_doc();
    let mut previous: Option<NodeId> = None;
    let note_bytes = 3 * 1024 * 768 * 4;
    let mut first: Vec<Weak<DecodedImage>> = Vec::new();
    for n in 0..12 {
        if let Some(old) = previous.take() {
            doc.discard_node(old);
        }
        let names = srcs("unused-notes", "1024x768", n, 3);
        previous = Some(page(&mut doc, &names));
        settle(&mut doc, &names);
        if n == 0 {
            first = names.iter().map(|s| weak(&doc, s)).collect();
        }
        let held = doc.tree.image_cache.decoded_bytes();
        assert!(
            held <= note_bytes + UNUSED_BUDGET_BYTES,
            "note {n}: the cache held {} MiB, {} MiB of it unused",
            held / MIB,
            (held - note_bytes) / MIB
        );
        assert!(doc.tree.image_cache.idle_bytes() <= UNUSED_BUDGET_BYTES);
    }
    assert!(
        first.iter().all(|w| w.upgrade().is_none()),
        "the first note's photos are freed"
    );
}

/// Five 4 MiB pictures let go of one at a time, and nothing else loads (an
/// app that then sits idle): the next layout sweeps, and of the 20 MiB no
/// node uses it drops the picture let go of first, which brings the rest to
/// the budget. The other four are kept, the very pictures they were.
#[test]
fn letting_go_drops_the_pictures_let_go_of_longest_ago_first() {
    let mut doc = new_doc();
    let body = doc.body();
    let names = srcs("unused-lru", "1024x1024", 0, 5);
    let imgs: Vec<NodeId> = names.iter().map(|s| img(&mut doc, body, s)).collect();
    settle(&mut doc, &names);
    let held: Vec<Weak<DecodedImage>> = names.iter().map(|s| weak(&doc, s)).collect();
    let sweeps = doc.tree.image_cache.sweeps();

    for node in imgs {
        doc.discard_node(node);
    }
    doc.resolve_layout(800.0, 600.0);

    assert_eq!(
        doc.tree.image_cache.sweeps(),
        sweeps + 1,
        "letting go swept"
    );
    assert!(
        !doc.tree.image_cache.contains(&names[0]),
        "the oldest let-go"
    );
    assert!(held[0].upgrade().is_none(), "is freed");
    for (src, was) in names[1..].iter().zip(&held[1..]) {
        let now = doc.tree.image_cache.get_shared(src).expect("kept");
        assert!(Arc::ptr_eq(now, &was.upgrade().expect("alive")), "{src}");
    }
    assert_eq!(doc.tree.image_cache.idle_bytes(), UNUSED_BUDGET_BYTES);
}

/// One `<img>` whose `src` is rewritten to the next 8 MiB picture, eight
/// times: each rewrite lets go of the last, so the cache never holds more
/// than the picture shown and the budget, though it grew by the 32 MiB floor
/// only once.
#[test]
fn rewriting_a_src_lets_go_of_the_picture_it_named() {
    let mut doc = new_doc();
    let body = doc.body();
    let names = srcs("unused-src", "1024x2048", 0, 8);
    let shown = img(&mut doc, body, &names[0]);
    settle(&mut doc, &names[..1]);
    for src in &names[1..] {
        doc.set_attribute(shown, "src", src);
        settle(&mut doc, std::slice::from_ref(src));
        let held = doc.tree.image_cache.decoded_bytes();
        assert!(
            held <= 8 * MIB + UNUSED_BUDGET_BYTES,
            "{src}: the cache held {} MiB",
            held / MIB
        );
    }
    // And removing it lets go of the last one.
    doc.remove_attribute(shown, "src");
    for _ in 0..3 {
        doc.resolve_layout(800.0, 600.0);
    }
    assert!(doc.tree.image_cache.decoded_bytes() <= UNUSED_BUDGET_BYTES);
    assert!(
        doc.tree.image_cache.idle_bytes() <= UNUSED_BUDGET_BYTES,
        "what is left is within the budget"
    );
}

/// A background whose `url()` changes as a class does lets go of the
/// picture its style no longer names.
#[test]
fn a_style_that_stops_naming_a_url_lets_go_of_its_picture() {
    let mut doc = new_doc();
    let body = doc.body();
    let names = srcs("unused-bg", "1024x2048", 0, 8);
    let div = doc.create_element("div");
    doc.append_child(body, div);
    let mut first: Option<Weak<DecodedImage>> = None;
    for src in &names {
        doc.set_attribute(
            div,
            "style",
            &format!("width: 100px; height: 100px; background-image: url({src})"),
        );
        settle(&mut doc, std::slice::from_ref(src));
        first.get_or_insert_with(|| weak(&doc, src));
        let held = doc.tree.image_cache.decoded_bytes();
        assert!(
            held <= 8 * MIB + UNUSED_BUDGET_BYTES,
            "{src}: the cache held {} MiB",
            held / MIB
        );
    }
    assert!(first.unwrap().upgrade().is_none(), "the first is freed");
}

/// Small pictures let go of, under the floor in all (a list scrolling
/// 16 KiB avatars out), bring on no sweep: each sweep is paid for by at
/// least `RELEASE_FLOOR_BYTES` let go of.
#[test]
fn small_pictures_let_go_of_do_not_sweep_each_frame() {
    let mut doc = new_doc();
    let names = srcs("unused-small", "64x64", 0, 40);
    let shown = page(&mut doc, &names);
    settle(&mut doc, &names);
    const { assert!(40 * 64 * 64 * 4 < RELEASE_FLOOR_BYTES) };
    let sweeps = doc.tree.image_cache.sweeps();
    doc.discard_node(shown);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(doc.tree.image_cache.sweeps(), sweeps, "no sweep");
    assert!(names.iter().all(|s| doc.tree.image_cache.contains(s)));
}

/// Removing an `<img>`'s `src` lets go of its picture: a 20 MiB one, over the
/// budget on its own, is dropped at the next layout.
#[test]
fn removing_a_src_lets_go_of_its_picture() {
    let mut doc = new_doc();
    let body = doc.body();
    let names = srcs("unused-remove", "2048x2560", 0, 1);
    let shown = img(&mut doc, body, &names[0]);
    settle(&mut doc, &names);
    let held = weak(&doc, &names[0]);
    let sweeps = doc.tree.image_cache.sweeps();

    doc.remove_attribute(shown, "src");
    doc.resolve_layout(800.0, 600.0);

    assert_eq!(
        doc.tree.image_cache.sweeps(),
        sweeps + 1,
        "letting go swept"
    );
    assert!(!doc.tree.image_cache.contains(&names[0]));
    assert!(held.upgrade().is_none(), "the picture is freed");
}

/// A picture let go of by one node but still shown by another is kept, even
/// when it was let go of first and the sweep drops others to the budget.
#[test]
fn a_picture_still_shown_is_kept_whenever_it_was_let_go_of() {
    let mut doc = new_doc();
    let body = doc.body();
    let shared = srcs("unused-shared-kept", "1024x1024", 0, 1).remove(0);
    let names = srcs("unused-shared-kept", "1024x1024", 1, 5);
    let a = img(&mut doc, body, &shared);
    img(&mut doc, body, &shared);
    let imgs: Vec<NodeId> = names.iter().map(|s| img(&mut doc, body, s)).collect();
    let mut all = names.clone();
    all.push(shared.clone());
    settle(&mut doc, &all);
    let was = weak(&doc, &shared);

    doc.discard_node(a);
    for node in imgs {
        doc.discard_node(node);
    }
    doc.resolve_layout(800.0, 600.0);

    let now = doc.tree.image_cache.get_shared(&shared).expect("kept");
    assert!(Arc::ptr_eq(now, &was.upgrade().expect("alive")));
    assert!(
        !doc.tree.image_cache.contains(&names[0]),
        "the oldest unused let-go is dropped"
    );
    assert_eq!(doc.tree.image_cache.idle_bytes(), UNUSED_BUDGET_BYTES);
}

/// Rows of a list sharing five 4 MiB pictures (20 MiB, over the budget),
/// one row of each scrolled out and another scrolled in every frame: each
/// frame lets go of all five, and every one is still shown. That costs a few
/// sweeps while the release floor rises, then none, and nothing is dropped.
#[test]
fn rows_sharing_pictures_scrolled_out_and_in_stop_sweeping() {
    let mut doc = new_doc();
    let body = doc.body();
    let names = srcs("unused-rows", "1024x1024", 0, 5);
    let mut rows: Vec<Vec<NodeId>> = names
        .iter()
        .map(|s| (0..3).map(|_| img(&mut doc, body, s)).collect())
        .collect();
    settle(&mut doc, &names);
    let held: Vec<Weak<DecodedImage>> = names.iter().map(|s| weak(&doc, s)).collect();
    let start = doc.tree.image_cache.sweeps();

    let mut scroll = |doc: &mut RinchDocument, frames: usize| {
        for _ in 0..frames {
            for (src, users) in names.iter().zip(rows.iter_mut()) {
                doc.discard_node(users.remove(0));
                users.push(img(doc, body, src));
            }
            doc.resolve_layout(800.0, 600.0);
        }
    };
    scroll(&mut doc, 20);
    let settled = doc.tree.image_cache.sweeps();
    assert!(
        settled - start <= 4,
        "{} sweeps while the floor rose",
        settled - start
    );
    scroll(&mut doc, 40);
    assert_eq!(
        doc.tree.image_cache.sweeps(),
        settled,
        "then no more sweeps"
    );
    for (src, was) in names.iter().zip(&held) {
        let now = doc.tree.image_cache.get_shared(src).expect("kept");
        assert!(Arc::ptr_eq(now, &was.upgrade().expect("alive")), "{src}");
    }
}
