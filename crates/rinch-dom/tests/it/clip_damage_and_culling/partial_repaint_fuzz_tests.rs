//! A software frame that repaints only its damage against a whole repaint of
//! the same document, pixel for pixel, over random sequences of changes.
//!
//! Every box of the page may hold more than fits it (text, blocks, positioned
//! and shadowed children), since that is what a damage rect taken from the
//! changed box alone leaves behind: a page is changed one or two edits at a
//! time (style properties, text, content, boxes removed and moved, scrolls)
//! and painted after each step the way `RinchApp::build_pixels` paints it, at
//! scale 1, 1.25 and 1.5.
//!
//! The sequence is reproducible from its seed. A failure is shortened to the
//! edits it needs and printed. `RINCH_DAMAGE_FUZZ_SEEDS=<n>` runs more seeds,
//! `RINCH_DAMAGE_FUZZ_SEED=<n>` one. The cases it has found are pinned one at a
//! time in `overflow_damage_tests.rs`.

use parley::fontique::{Blob, FontInfoOverride};
use peniko::Brush;
use peniko::kurbo::{Point, Rect};
use rinch_core::dom::{DomContent, DomScroll, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;
use rinch_dom::paint::{
    MAX_SOFTWARE_DAMAGE_RECTS, compute_damage_with_max_rects, paint_document, paint_document_damage,
};

const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
pub(super) const W: f32 = 320.0;
pub(super) const H: f32 = 240.0;
pub(super) const SCALES: [f64; 3] = [1.0, 1.25, 1.5];
/// Edits after the page's own boxes are styled.
const EDITS: usize = 24;
/// The boxes the page starts with.
const BOXES: usize = 6;
/// The most a channel may differ: a translucent layer composited over part of
/// itself rounds a step apart (#889, item 6).
const ROUNDING: u8 = 2;

const TEXTS: [&str; 5] = [
    "Score 73151",
    "Some more words that wrap onto several lines",
    "gjpqy",
    "Unbreakablelongword",
    "",
];

const CONTENTS: [&str; 11] = [
    "plain words that wrap here",
    "<div style='height: 40px; width: 70%; background: rgba(207, 11, 169, 0.5)'>row</div><p style='margin: 3px'>Some more words</p><div style='height: 60px; margin-left: 20px; background: rgba(192, 141, 1, 0.4)'></div>",
    "<div style='width: 130px; height: 20px; background: rgb(200, 30, 30)'></div>",
    "<div style='position: absolute; left: 30px; top: 25px; width: 60px; height: 50px; background: rgb(20, 140, 60)'>abs</div>",
    "<div style='position: relative; z-index: -1; width: 90px; height: 70px; background: rgb(40, 200, 90)'></div>",
    "<div style='position: relative; z-index: 3; left: 25px; width: 60px; height: 60px; background: rgb(90, 90, 220)'>over</div>",
    "a <b style='color: rgb(200, 0, 0)'>bold</b> and <span style='background: rgb(250, 220, 90); padding: 4px'>pill</span> line",
    "<div style='margin: 10px; width: 50px; height: 60px; box-shadow: 8px 8px 6px rgba(0, 0, 0, 0.6); background: rgb(240, 240, 240)'></div>",
    "<span>in <div style='height: 9px; background: rgb(250, 160, 40)'><div style='height: 40px; width: 90px; background: rgba(70, 0, 130, 0.7)'></div></div> out</span>",
    "<span>ab <div style='display: inline-block; width: 20px; height: 9px'><div style='height: 40px; width: 90px; background: rgba(0, 110, 90, 0.7)'></div></div></span>",
    "<div><div style='height: 45px; width: 100px; background: rgba(0, 120, 200, 0.6)'>deep</div><div>and text below</div></div>",
];

const PROPERTIES: [(&str, &[&str]); 25] = [
    ("opacity", &["1", "0.9", "0.4", "0.2", "0"]),
    (
        "filter",
        &[
            "none",
            "grayscale(1)",
            "brightness(0.5)",
            "invert(1)",
            "blur(2px)",
            "drop-shadow(10px 6px 0 rgb(200, 0, 90))",
        ],
    ),
    (
        "transform",
        &[
            "none",
            "translate(12px, 7px)",
            "scale(1.2)",
            "rotate(15deg)",
            "translateX(-9px)",
        ],
    ),
    ("visibility", &["visible", "hidden"]),
    ("z-index", &["auto", "0", "1", "3", "-1"]),
    ("position", &["static", "relative", "absolute"]),
    ("overflow", &["visible", "hidden", "auto", "clip"]),
    ("overflow-x", &["visible", "clip"]),
    ("color", &["black", "rgb(220, 0, 40)", "rgb(0, 60, 220)"]),
    (
        "background",
        &["none", "rgb(230, 200, 80)", "rgba(20, 90, 190, 0.4)"],
    ),
    (
        "text-shadow",
        &["none", "6px 9px 0 red", "-8px -6px 0 blue"],
    ),
    (
        "box-shadow",
        &["none", "0 0 0 9px teal", "12px 14px 8px rgba(0, 0, 0, 0.7)"],
    ),
    ("outline", &["none", "3px solid orange", "6px solid navy"]),
    ("outline-offset", &["0", "7px"]),
    (
        "text-decoration",
        &["none", "underline", "underline wavy red", "line-through"],
    ),
    ("border", &["none", "3px solid rgb(9, 90, 9)"]),
    ("border-radius", &["0", "14px"]),
    ("width", &["auto", "25px", "66px", "110px"]),
    ("height", &["auto", "0", "8px", "18px", "36px", "80px"]),
    ("margin", &["0", "12px 0 0 17px", "-8px"]),
    ("display", &["block", "none", "flex", "inline-block"]),
    ("white-space", &["normal", "nowrap"]),
    ("line-height", &["normal", "8px", "30px"]),
    (
        "mask-image",
        &["none", "linear-gradient(black, transparent)"],
    ),
    ("font-size", &["14px", "22px"]),
];

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) % n as u64) as usize
    }

    fn range(&mut self, from: i32, to: i32) -> i32 {
        from + self.below((to - from) as usize) as i32
    }

    fn pick<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.below(of.len())]
    }
}

/// One change, naming its element by its index in document order under the
/// page (modulo how many there are).
#[derive(Clone, Debug)]
enum Edit {
    Style(usize, String),
    Set(usize, &'static str, &'static str),
    Text(usize, &'static str),
    Html(usize, &'static str),
    Remove(usize),
    /// Element `.0` to the end of element `.1`.
    Move(usize, usize),
    Scroll(usize, f64),
}

/// A sequence: the edits of each painted step.
#[derive(Clone, Debug)]
struct Plan {
    scale: f64,
    steps: Vec<Vec<Edit>>,
}

fn box_style(rng: &mut Rng) -> String {
    format!(
        "position: {}; left: {}px; top: {}px; width: {}px; height: {}px; background: rgba({}, {}, {}, {}); z-index: {}",
        rng.pick(&["absolute", "absolute", "absolute", "relative", "static"]),
        rng.range(-10, 230),
        rng.range(-10, 150),
        rng.range(20, 110),
        rng.range(6, 80),
        rng.below(256),
        rng.below(256),
        rng.below(256),
        rng.pick(&["1", "0.5", "0.2"]),
        rng.pick(&["auto", "auto", "0", "1", "2", "-1"]),
    )
}

fn plan(seed: u64) -> Plan {
    let mut rng = Rng::new(seed);
    let scale = SCALES[rng.below(SCALES.len())];
    let mut first = Vec::new();
    // Last box first: content adds elements after the box it is given to.
    for i in (0..BOXES).rev() {
        first.push(Edit::Style(i, box_style(&mut rng)));
        first.push(Edit::Html(i, rng.pick(&CONTENTS)));
    }
    let mut steps = vec![first];
    for _ in 0..EDITS {
        let edits = 1 + usize::from(rng.below(5) == 0);
        steps.push(
            (0..edits)
                .map(|_| {
                    let at = rng.below(64);
                    match rng.below(20) {
                        0 => Edit::Style(at, box_style(&mut rng)),
                        1 | 2 => Edit::Text(at, rng.pick(&TEXTS)),
                        3 | 4 => Edit::Html(at, rng.pick(&CONTENTS)),
                        5 => Edit::Remove(at),
                        6 => Edit::Move(at, rng.below(64)),
                        7 => Edit::Scroll(at, rng.range(0, 60) as f64),
                        _ => {
                            let (property, values) = PROPERTIES[rng.below(PROPERTIES.len())];
                            Edit::Set(at, property, rng.pick(values))
                        }
                    }
                })
                .collect(),
        );
    }
    Plan { scale, steps }
}

/// The page's elements in document order.
fn elements(doc: &RinchDocument) -> Vec<NodeId> {
    doc.query_selector_all("#page *")
}

fn apply(doc: &mut RinchDocument, edit: &Edit) {
    let all = elements(doc);
    if all.is_empty() {
        return;
    }
    let el = |at: usize| all[at % all.len()];
    match *edit {
        Edit::Style(at, ref style) => doc.set_attribute(el(at), "style", style),
        Edit::Set(at, property, value) => doc.set_style(el(at), property, value),
        Edit::Text(at, text) => doc.set_text_content(el(at), text),
        Edit::Html(at, html) => doc.set_inner_html(el(at), html),
        Edit::Remove(at) => doc.remove_node(el(at)),
        Edit::Move(at, to) => {
            let mut above = Some(el(to).0);
            while let Some(id) = above {
                if id == el(at).0 {
                    return;
                }
                above = doc.tree.get(id).and_then(|n| n.parent);
            }
            doc.append_child(el(to), el(at));
        }
        // Scrollers only: `what_a_scroll_offset_moves_past_a_box_is_repainted`
        // has the offset another box holds.
        Edit::Scroll(at, top) => {
            if doc.tree.get(el(at).0).is_some_and(|n| n.clips_overflow()) {
                doc.set_scroll_top(el(at), top);
            }
        }
    }
}

/// The page and the pixels its frames have left on screen.
pub(super) struct Screen {
    pub(super) doc: RinchDocument,
    scale: f64,
    painter: TinySkiaPainter,
    whole: TinySkiaPainter,
    lcx: parley::LayoutContext<Brush>,
    /// What the last partial frame repainted.
    damaged: Vec<Rect>,
}

/// What a frame repainted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Painted {
    Nothing,
    Part,
    Whole,
}

impl Screen {
    pub(super) fn new(scale: f64) -> Self {
        let mut doc = RinchDocument::new();
        doc.set_device_pixel_ratio(scale as f32);
        doc.font_cx.collection.register_fonts(
            Blob::new(std::sync::Arc::new(INTER)),
            Some(FontInfoOverride {
                family_name: Some("PartialInter"),
                ..Default::default()
            }),
        );
        let body = doc.body();
        let boxes: String = (0..BOXES).map(|_| "<div></div>").collect();
        doc.set_inner_html(
            body,
            &format!(
                "<div id=\"page\" style=\"font: 14px PartialInter; height: 240px\">{boxes}</div>"
            ),
        );
        doc.set_attribute(body, "style", "margin: 0");
        let (w, h) = (
            (W as f64 * scale).round() as u32,
            (H as f64 * scale).round() as u32,
        );
        Self {
            doc,
            scale,
            painter: TinySkiaPainter::new(w, h),
            whole: TinySkiaPainter::new(w, h),
            lcx: parley::LayoutContext::new(),
            damaged: Vec::new(),
        }
    }

    /// Lay out and paint as the software shell does: the damage, or all of it.
    pub(super) fn frame(&mut self, first: bool) -> Painted {
        self.doc.resolve_layout(W, H);
        let (w, h) = (self.painter.width() as f64, self.painter.height() as f64);
        let tree = &self.doc.tree;
        let damage =
            compute_damage_with_max_rects(tree, self.scale, w, h, MAX_SOFTWARE_DAMAGE_RECTS);
        let whole = first || damage.is_full() || tree.damage.whole_document_damaged;
        self.doc.tree.consume_paint_dirty();
        if whole {
            self.painter.fill_white();
            paint_document(
                &self.doc.tree,
                &mut self.painter,
                self.scale,
                (W, H),
                &mut self.doc.font_cx,
                &mut self.lcx,
            );
            return Painted::Whole;
        }
        self.damaged.clear();
        if damage.is_empty() {
            return Painted::Nothing;
        }
        self.damaged = damage.rects().to_vec();
        for r in damage.rects() {
            self.painter.clear_rect_white(
                r.x0 as u32,
                r.y0 as u32,
                r.width() as u32,
                r.height() as u32,
            );
        }
        paint_document_damage(
            &self.doc.tree,
            &mut self.painter,
            self.scale,
            (W, H),
            &mut self.doc.font_cx,
            &mut self.lcx,
            &damage,
        );
        Painted::Part
    }

    /// The pixels on screen that a whole repaint draws otherwise.
    pub(super) fn stale(&mut self) -> Vec<(u32, u32)> {
        self.whole.fill_white();
        paint_document(
            &self.doc.tree,
            &mut self.whole,
            self.scale,
            (W, H),
            &mut self.doc.font_cx,
            &mut self.lcx,
        );
        let w = self.whole.width();
        let differs =
            |(a, b): (&[u8; 4], &[u8; 4])| a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > ROUNDING);
        self.painter
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(self.whole.pixels().as_chunks::<4>().0.iter())
            .enumerate()
            .filter(|(_, px)| differs(*px))
            .map(|(i, _)| (i as u32 % w, i as u32 / w))
            .collect()
    }
}

/// Paint `plan`'s steps; the first after which the screen is stale.
fn first_stale(plan: &Plan, partial: &mut usize) -> Option<(usize, Vec<(u32, u32)>)> {
    replay(&mut Screen::new(plan.scale), plan, partial)
}

fn replay(
    screen: &mut Screen,
    plan: &Plan,
    partial: &mut usize,
) -> Option<(usize, Vec<(u32, u32)>)> {
    for (i, edits) in plan.steps.iter().enumerate() {
        for edit in edits {
            apply(&mut screen.doc, edit);
        }
        let painted = screen.frame(i == 0);
        if painted == Painted::Whole {
            continue;
        }
        *partial += usize::from(painted == Painted::Part);
        let stale = screen.stale();
        if !stale.is_empty() {
            return Some((i, stale));
        }
    }
    None
}

/// How many failing plans are shortened, and with how many replays each. The
/// rest are named by their seed, to run alone.
const SHORTENED: usize = 3;
const REPLAYS: usize = 150;

/// `plan` without edits it stays stale without, as far as [`REPLAYS`] go.
fn shorten(mut plan: Plan, last: usize) -> Plan {
    plan.steps.truncate(last + 1);
    let mut left = REPLAYS;
    let mut first_stale = |plan: &Plan, partial: &mut usize| {
        left = left.checked_sub(1)?;
        super::partial_repaint_fuzz_tests::first_stale(plan, partial)
    };
    let mut again = true;
    while again {
        again = false;
        for step in (0..plan.steps.len()).rev() {
            // Whole steps first (the first is the page itself), then edits.
            let mut without = plan.clone();
            without.steps.remove(step);
            if step > 0 && first_stale(&without, &mut 0).is_some() {
                plan = without;
                again = true;
                continue;
            }
            for edit in (0..plan.steps[step].len()).rev() {
                let mut without = plan.clone();
                without.steps[step].remove(edit);
                if first_stale(&without, &mut 0).is_some() {
                    plan = without;
                    again = true;
                }
            }
        }
    }
    plan
}

fn report(seed: u64, plan: Plan, last: usize) {
    let plan = shorten(plan, last);
    let mut screen = Screen::new(plan.scale);
    let (step, stale) = replay(&mut screen, &plan, &mut 0).expect("shortened to a stale plan");
    // Damaged and still wrong is a painter that left something out there.
    let damaged = |&&(x, y): &&(u32, u32)| {
        let at = Point::new(x as f64 + 0.5, y as f64 + 0.5);
        screen.damaged.iter().any(|r| r.contains(at))
    };
    let repainted = stale.iter().filter(damaged).count();
    let xs = || stale.iter().map(|p| p.0);
    let ys = || stale.iter().map(|p| p.1);
    eprintln!(
        "seed {seed}, scale {}, step {step}: {} stale pixels, x {}..={}, y {}..={}",
        plan.scale,
        stale.len(),
        xs().min().unwrap(),
        xs().max().unwrap(),
        ys().min().unwrap(),
        ys().max().unwrap(),
    );
    eprintln!("  {repainted} of them in the damage, {:?}", screen.damaged);
    for (i, edits) in plan.steps.iter().enumerate() {
        eprintln!("  {i}: {edits:?}");
    }
}

#[test]
fn a_partial_repaint_leaves_what_a_whole_one_draws() {
    let var = |name: &str| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
    let seeds = match var("RINCH_DAMAGE_FUZZ_SEED") {
        Some(seed) => seed..seed + 1,
        None => 0..var("RINCH_DAMAGE_FUZZ_SEEDS").unwrap_or(40),
    };
    // Each thread takes every nth seed: a document stays on its own.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8)) as u64;
    let found: Vec<(usize, Vec<(u64, usize)>)> = std::thread::scope(|scope| {
        let runs: Vec<_> = (0..threads)
            .map(|nth| {
                let seeds = seeds.clone().skip(nth as usize).step_by(threads as usize);
                scope.spawn(move || {
                    let mut partial = 0;
                    let failed = seeds
                        .filter_map(|seed| {
                            first_stale(&plan(seed), &mut partial).map(|(step, _)| (seed, step))
                        })
                        .collect();
                    (partial, failed)
                })
            })
            .collect();
        runs.into_iter().map(|run| run.join().unwrap()).collect()
    });
    let partial: usize = found.iter().map(|(partial, _)| partial).sum();
    let mut failed: Vec<(u64, usize)> = found.into_iter().flat_map(|(_, f)| f).collect();
    failed.sort_unstable();
    for &(seed, step) in failed.iter().take(SHORTENED) {
        report(seed, plan(seed), step);
    }
    let run = (seeds.end - seeds.start) as usize;
    eprintln!("{partial} partial frames over {run} sequences");
    assert!(
        failed.is_empty(),
        "stale pixels for (seed, step) {failed:?}"
    );
    // The oracle says nothing about a frame that repainted everything.
    assert!(
        run < 20 || partial > run * EDITS / 3,
        "only {partial} partial frames over {run} sequences"
    );
}
