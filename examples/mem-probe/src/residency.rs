//! `--text-residency SCENE`: the bytes of shaped text a document holds, by
//! why that text is unseen, headless (no window, no renderer).
//!
//! Every IFC root (a block whose inline content is laid out as one text
//! layout) keeps an `InlineLayout`; its Parley layout, the shaped lines, is
//! the large part, and `rinch_dom::text_residency` drops it once paint has
//! stopped drawing the root (`docs/internals/memory.md`, "Shaped text out of
//! view"). This mode mounts a scene in `rinch::testing::TestApp`, settles it
//! (`--scrolls N` first scrolls it N times by 700 px, settling after each),
//! and prints JSON lines:
//!
//! - one `heap` line: the live heap as the scene stands, eviction having
//!   run (`heap_kb`), and once every root is shaped again and the restores
//!   settled (`heap_all_shaped_kb`); the size of a copy of the document's
//!   `FontContext` (`font_cx_copy_kb`, 0 when nothing was evicted), which
//!   eviction keeps frozen to shape again in, so that `heap_all_shaped_kb`
//!   less it is what the document would hold had it never evicted (the
//!   frozen layout context's scratch buffers are not counted); the roots,
//!   the roots evicted now, from the perf counters of that re-shaping alone
//!   the roots it restored and how many came back with lines other than the
//!   ones evicted (`TextRestoreMismatches`, which should be 0), and whether
//!   the restores were settled (`settled`: layout was clean, so the
//!   residency pass ran; when `false`, the restored roots still hold their
//!   line summaries and `heap_all_shaped_kb` counts them);
//! - one line per category that has roots, with every root shaped: the
//!   roots, the bytes their Parley layouts hold (`parley_kb`) and the bytes
//!   of the rest of their `InlineLayout` (`rest_kb`: the text, the child
//!   positions, the spans).
//!
//! A root's category is the first that applies: `detached` (not connected to
//! the document), `display_none` (it or an ancestor is `display: none`),
//! `scrolled_away` (outside an ancestor that scrolls), `overflow_clipped`
//! (outside an ancestor that clips but does not scroll), `outside_window`
//! (outside the 1280x800 window), else `visible`. The test is a root's
//! border box against each clipping ancestor's border box, so it does not
//! know hoisted (fixed, or absolute past the scroller) boxes, which paint
//! does not clip to that ancestor. The bytes are measured by
//! dropping the layouts, so the lines come last and the scene ends there.
//!
//! Scenes: `text` and `markup` (the windowed probe's pages: 3000 plain or
//! marked-up paragraphs in a scroller) and `zoo` (each of ui-zoo's sections
//! but the media and network ones, mounted afresh, one report each).

use crate::heap;
use crate::scenes::{self, Scene};
use rinch::prelude::*;
use rinch::testing::TestApp;
use rinch_dom::computed_style::{DisplayValue, OverflowValue};
use rinch_dom::node::NodeTree;
use rinch_dom::perf::Counter;

/// The window the scenes are mounted in.
const WINDOW: (u32, u32) = (1280, 800);

/// Why an IFC root's text is, or is not, seen.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Category {
    Visible,
    ScrolledAway,
    OverflowClipped,
    OutsideWindow,
    DisplayNone,
    Detached,
}

impl Category {
    const ALL: [Category; 6] = [
        Category::Visible,
        Category::ScrolledAway,
        Category::OverflowClipped,
        Category::OutsideWindow,
        Category::DisplayNone,
        Category::Detached,
    ];

    fn name(self) -> &'static str {
        match self {
            Category::Visible => "visible",
            Category::ScrolledAway => "scrolled_away",
            Category::OverflowClipped => "overflow_clipped",
            Category::OutsideWindow => "outside_window",
            Category::DisplayNone => "display_none",
            Category::Detached => "detached",
        }
    }
}

/// A box as `(x0, y0, x1, y1)` in layout pixels.
type Box4 = (f64, f64, f64, f64);

fn border_box(tree: &NodeTree, id: u64) -> Box4 {
    let r = rinch_dom::paint::painted_border_box(tree, id, 1.0);
    (r.x0, r.y0, r.x1, r.y1)
}

fn meets(a: Box4, b: Box4) -> bool {
    a.0 < b.2 && a.2 > b.0 && a.1 < b.3 && a.3 > b.1
}

fn classify(tree: &NodeTree, id: u64) -> Category {
    let mut cur = Some(id);
    let mut connected = false;
    let mut hidden = false;
    while let Some(c) = cur {
        let Some(n) = tree.nodes.get(c) else { break };
        hidden |= n.computed_style.display == DisplayValue::None;
        if c == tree.root_id {
            connected = true;
            break;
        }
        cur = n.parent;
    }
    if !connected {
        return Category::Detached;
    }
    if hidden {
        return Category::DisplayNone;
    }
    let own = border_box(tree, id);
    let mut ancestor = tree.nodes.get(id).and_then(|n| n.parent);
    while let Some(a) = ancestor {
        let Some(n) = tree.nodes.get(a) else { break };
        let cs = &n.computed_style;
        let clips = |o| o != OverflowValue::Visible;
        if (clips(cs.overflow_x) || clips(cs.overflow_y)) && !meets(own, border_box(tree, a)) {
            let scrolls = |o| matches!(o, OverflowValue::Auto | OverflowValue::Scroll);
            return if scrolls(cs.overflow_x) || scrolls(cs.overflow_y) {
                Category::ScrolledAway
            } else {
                Category::OverflowClipped
            };
        }
        ancestor = n.parent;
    }
    let window = (0.0, 0.0, f64::from(WINDOW.0), f64::from(WINDOW.1));
    if meets(own, window) {
        Category::Visible
    } else {
        Category::OutsideWindow
    }
}

fn live_kb() -> f64 {
    heap::live_and_peak().0 as f64 / 1024.0
}

/// Prints the scene's lines (see the module docs), dropping its layouts.
fn report(label: &str, app: &mut TestApp) {
    let doc = app
        .app()
        .doc()
        .expect("a mounted app has a document")
        .clone();
    let mut doc = doc.borrow_mut();
    let tree = &mut doc.tree;
    let evicted_now = rinch_dom::text_residency::evicted_count(tree);
    let roots: Vec<u64> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.text_layout.is_some())
        .map(|(id, _)| id)
        .collect();
    let heap_kb = live_kb();
    // The counters are a frame's: start them at the re-shaping.
    tree.perf.reset();
    for &id in &roots {
        rinch_dom::text_residency::ensure_shaped(tree, id);
    }
    let restored = tree.perf.get(Counter::TextLayoutsRestored);
    let mismatches = tree.perf.get(Counter::TextRestoreMismatches);
    // A restored root keeps what eviction kept of it (its line summary)
    // until the residency pass settles it; no frame was painted since the
    // last pass, so this pass only settles.
    // The pass returns early, settling nothing, while layout is dirty.
    let settled = !doc.tree.invalidation.layout_dirty;
    doc.settle_text_residency();
    let heap_all_shaped_kb = live_kb();
    // Eviction also keeps a frozen copy of the document's `FontContext` to
    // shape again in, for as long as the fonts do not change, so a document
    // that never evicted holds less than `heap_all_shaped_kb` by its size.
    // That copy is private: measure an equal one.
    let font_cx_copy_kb = if evicted_now > 0 {
        let before = live_kb();
        let copy = doc.font_cx.clone();
        let size = live_kb() - before;
        drop(copy);
        size
    } else {
        0.0
    };
    println!(
        "{{\"probe\":\"text-residency\",\"scene\":\"{label}\",\"line\":\"heap\",\
         \"heap_kb\":{heap_kb:.1},\"heap_all_shaped_kb\":{heap_all_shaped_kb:.1},\
         \"font_cx_copy_kb\":{font_cx_copy_kb:.1},\"roots\":{},\"evicted_now\":{evicted_now},\
         \"restored\":{restored},\"mismatches\":{mismatches},\"settled\":{settled}}}",
        roots.len(),
    );
    let tree = &mut doc.tree;
    let mut by_category = vec![Vec::new(); Category::ALL.len()];
    for id in roots {
        by_category[classify(tree, id) as usize].push(id);
    }
    for (category, ids) in Category::ALL.into_iter().zip(by_category) {
        if ids.is_empty() {
            continue;
        }
        // Each half is moved out first and dropped as one, so what the
        // allocator gets back is that half's bytes and nothing else.
        let start = live_kb();
        let mut parleys = Vec::with_capacity(ids.len());
        for &id in &ids {
            if let Some(il) = tree.nodes.get_mut(id).and_then(|n| n.text_layout.as_mut()) {
                parleys.push(std::mem::replace(
                    &mut il.layout,
                    parley::Layout::new().into(),
                ));
            }
        }
        drop(parleys);
        let after_parley = live_kb();
        let mut rest = Vec::with_capacity(ids.len());
        for &id in &ids {
            if let Some(n) = tree.nodes.get_mut(id) {
                rest.push(n.text_layout.take());
            }
        }
        drop(rest);
        println!(
            "{{\"probe\":\"text-residency\",\"scene\":\"{label}\",\"line\":\"{}\",\
             \"roots\":{},\"parley_kb\":{:.1},\"rest_kb\":{:.1}}}",
            category.name(),
            ids.len(),
            start - after_parley,
            after_parley - live_kb(),
        );
    }
}

/// Runs `--text-residency scene` (`scrolls` screens scrolled first).
pub fn run(scene: &str, scrolls: usize) -> Result<(), String> {
    match scene {
        "text" => page(Scene::Text, scrolls),
        "markup" => page(Scene::Markup, scrolls),
        "zoo" if scrolls > 0 => return Err("--scrolls does not apply to zoo".into()),
        "zoo" => zoo(),
        other => return Err(format!("no text-residency scene {other} (text|markup|zoo)")),
    }
    Ok(())
}

/// A scrolling page of the windowed probe's.
fn page(scene: Scene, scrolls: usize) {
    let mut app = TestApp::builder(move |scope: &mut RenderScope| scenes::build(scene, scope))
        .size(WINDOW.0, WINDOW.1)
        .mount();
    app.settle();
    for i in 0..scrolls {
        scenes::step(scene, i);
        app.settle();
    }
    report(&format!("{}+{scrolls}", scene.name()), &mut app);
}

/// Each of ui-zoo's sections, mounted afresh.
fn zoo() {
    ui_zoo::init_all_sections();
    for section in scenes::zoo_sections() {
        let index = section.index();
        let theme = ThemeProviderProps {
            primary_color: Some("blue".into()),
            ..Default::default()
        };
        rinch::setup_theme_css(&theme);
        let mut app = TestApp::builder(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "height: 100vh; overflow-y: auto;");
            root.append_child(&ui_zoo::section_content(scope, Signal::new(index)));
            root
        })
        .size(WINDOW.0, WINDOW.1)
        .theme(theme)
        .mount();
        app.settle();
        report(&format!("zoo/{section:?}"), &mut app);
    }
}
