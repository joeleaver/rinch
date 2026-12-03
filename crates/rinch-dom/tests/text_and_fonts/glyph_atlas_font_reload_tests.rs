//! The glyph atlas keeps one set of masks per installed font file, however
//! often the file leaves parley's source cache (`docs/internals/memory.md`,
//! fix 8).
//!
//! parley prunes a font context's source cache every time it starts a layout:
//! a font file no layout asked for in the last 128 builds leaves it. Before
//! the shared source cache (`rinch_dom::fonts`), the next layout that needed
//! the file loaded it again as a new blob with a new id, and the atlas, keyed
//! by that id, rasterised the whole face again in a new run. A view torn down
//! and built again (ui-zoo's sections, one after another) did that every
//! time: mem-probe's `zoo` scene grew about 85 runs and 1.3 MiB of masks a
//! round, never reused.
//!
//! The face here is the system's `sans-serif` (loaded from a file, which is
//! what the prune drops; an app-registered face is a blob in memory and never
//! reloads).
#![cfg(feature = "glyph-atlas")]

use peniko::Brush;
use rinch_core::dom::DomTree;
use rinch_dom::RinchDocument;
use rinch_dom::paint::glyph_atlas::{GlyphAtlas, SharedAtlas};
use rinch_dom::paint::painter::Painter;
use rinch_dom::paint::vello_painter::{GlyphStats, VelloPainter};

const VW: f32 = 640.0;
const VH: f32 = 4000.0;

const CSS: &str = "html, body { margin: 0; background: #fff; } \
                   p { margin: 0; font: 20px/24px sans-serif; color: #111; } \
                   .other { font-family: monospace; }";
const TEXT: &str = "<p>The quick brown fox jumps over the lazy dog</p>";

fn frame(doc: &mut RinchDocument, p: &mut VelloPainter) -> GlyphStats {
    doc.resolve_layout(VW, VH);
    p.reset();
    let mut cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(&doc.tree, p, 1.0, (VW, VH), &mut doc.font_cx, &mut cx);
    p.take_glyph_stats()
}

fn show(doc: &mut RinchDocument, html: &str) {
    let body = doc.body();
    doc.set_inner_html(body, html);
}

/// A view in the system's `sans-serif` is drawn, torn down, and built again
/// after more than 128 other layouts in another face: the masks it drew are
/// found again (no miss, no new run). Red without the shared source cache:
/// the face comes back as a new blob and every glyph is rasterised again in a
/// second run. It is also red without the atlas holding its runs' font files
/// when run alone; beside other tests another thread may hold the same blob,
/// so that half is pinned by the atlas's own unit test
/// `a_run_holds_its_font_file_until_it_is_evicted` (`glyph_atlas/tests/keys.rs`).
#[test]
fn a_view_built_again_after_the_source_cache_prunes_reuses_its_masks() {
    let mut doc = RinchDocument::new();
    doc.load_css(CSS);
    let atlas: SharedAtlas =
        std::rc::Rc::new(std::cell::RefCell::new(GlyphAtlas::with_budget(usize::MAX)));
    let mut p = VelloPainter::new();
    p.set_glyph_atlas(atlas.clone());

    show(&mut doc, TEXT);
    let first = frame(&mut doc, &mut p);
    assert!(
        first.atlas.misses > 0,
        "the view's glyphs were rasterised: {first:?}"
    );
    let runs = atlas.borrow().run_keys().len();
    let masks = atlas.borrow().len();

    // The view is gone; 200 paragraphs in another face are laid out (one
    // parley build each, each pruning the source cache), then the view
    // comes back.
    let others: String = (0..200)
        .map(|i| format!("<p class=\"other\">{i}</p>"))
        .collect();
    show(&mut doc, &others);
    frame(&mut doc, &mut p);
    show(&mut doc, TEXT);
    let again = frame(&mut doc, &mut p);

    assert_eq!(again.atlas.misses, 0, "nothing rasterised again: {again:?}");
    let other_runs = atlas.borrow().run_keys().len() - runs;
    assert!(
        other_runs <= 1,
        "only the other face's run was added, not a second sans-serif run: {:?}",
        atlas.borrow().run_keys()
    );
    assert!(
        atlas.borrow().len() > masks,
        "the other face's digits were drawn"
    );
}
