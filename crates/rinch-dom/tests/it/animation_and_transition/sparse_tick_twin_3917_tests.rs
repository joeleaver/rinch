//! What a document shows does not depend on how often it was ticked, or
//! restyled (#3917, and #3912 before it).
//!
//! A tick that moves nothing writes and cascades nothing (#3318, #3344), so a
//! cascade that misses a change is no longer repaired by the next tick. This
//! runs one random script of style changes, animations and transitions on
//! three documents with a pinned clock and compares them at every step:
//!
//! - `dense` is ticked and laid out at every step;
//! - `sparse` only when it says a tick is due (`animation_next_tick_due_ms`),
//!   or, in the other half of the scripts, only at some steps;
//! - `forced` is `dense` with the whole subtree cascaded afresh at every
//!   step, so a restyle that some change owed and did not get shows.
//!
//! In each document, an element that declares nothing of its own must also
//! have its parent's inherited values, whatever the others show.
//!
//! A second test takes the document ticked at every step past the end of all
//! that runs, and compares each element's whole style with a document that is
//! built with the last styles (#3984).
//!
//! A failure prints the shortest script found that still fails. By hand, more
//! seeds: `SPARSE_TICK_SEEDS=<first>:<end>`.
//!
//! **Left out**, being known and separate:
//! - the "Known gap" in `taffy_sync/transitions.rs`, a change of a property in
//!   the very frame an animation of it ends without a fill: each step lays out
//!   what its tick ended before it changes a style;
//! - an inheriting child with a transition of its own restarts it whenever the
//!   inherited value moves, as in Chrome, so what it shows does depend on the
//!   frames there were: only a document ticked when due has one here.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

const T0: f64 = 1_000_000.0;
const STEP_MS: f64 = 10.0;
const STEPS: usize = 60;

const CSS: &str = "
    html, body { margin: 0; }
    @keyframes hue { from { color: rgb(250, 0, 0); } to { color: rgb(0, 100, 200); } }
    @keyframes dim { from { color: rgb(10, 20, 30); } to { color: rgb(90, 80, 70); } }
    @keyframes size { from { font-size: 20px; } to { font-size: 40px; } }
    @keyframes both {
        from { color: rgb(200, 200, 0); font-size: 12px; }
        to { color: rgb(0, 200, 200); font-size: 36px; }
    }
    @keyframes back { 50% { font-size: 50px; color: rgb(5, 250, 5); } }
    @keyframes twice { from { font-size: 2em; color: currentcolor; } to { font-size: 1.5em; } }
    @keyframes ems { from { width: 2em; } to { width: 8em; } }
    @keyframes wide { from { width: 100px; } to { width: 300px; } }
    .p, .p > div { border: 1px solid; }
    .p { color: rgb(1, 2, 3); font-size: 16px; }
    .alt { color: rgb(120, 130, 140); font-size: 26px; }
    .deep { color: rgb(33, 66, 99); font-size: 22px; }
    .hold { animation: both 90ms linear both; }
";

const CLASSES: [&str; 3] = ["", "alt", "hold"];
const SIZES: [&str; 6] = [
    "",
    "font-size: 15px;",
    "font-size: 30px;",
    "font-size: 2em;",
    "letter-spacing: 1px;",
    "font-size: 30px; letter-spacing: 1px;",
];
const COLOURS: [&str; 5] = [
    "",
    "color: rgb(50, 60, 70);",
    "color: rgb(200, 10, 90);",
    "color: var(--x, rgb(7, 7, 7));",
    "--x: rgb(90, 180, 20);",
];
const WIDTHS: [&str; 5] = [
    "",
    "width: 6em;",
    "width: 200px;",
    "border-color: rgb(9, 9, 200);",
    "background-color: currentcolor; padding-left: 1em;",
];
const DISPLAYS: [&str; 3] = ["", "", "display: none;"];
const TRANSITIONS: [&str; 10] = [
    "",
    "transition: none;",
    "transition: font-size 100ms linear;",
    "transition: font-size 100ms linear 60ms;",
    "transition: color 120ms linear;",
    "transition: color 70ms linear 50ms, font-size 130ms linear;",
    "transition: all 110ms ease-in-out;",
    "transition: all 0s linear 80ms;",
    "transition: width 90ms linear, font-size 60ms linear -20ms;",
    "transition: all 300ms linear;",
];
/// The jump of a `steps()` is due within one look-ahead step of its time
/// (`animation::schedule::SCAN_STEP_MS`), so it falls between two steps here.
const ANIMATIONS: [&str; 20] = [
    "",
    "animation: none;",
    "animation: hue 80ms linear both;",
    "animation: hue 110ms linear;",
    "animation: hue 100ms linear 70ms both;",
    "animation: hue 100ms linear 70ms;",
    "animation: dim 100ms linear -30ms paused;",
    "animation: size 90ms linear forwards;",
    "animation: size 120ms linear 50ms backwards;",
    "animation: size 110ms steps(2, end) 2 alternate both;",
    "animation: both 100ms linear infinite alternate;",
    "animation: hue 70ms linear both, size 130ms linear;",
    "animation: size 60ms linear 40ms both, wide 150ms linear;",
    "animation: size 100ms linear -50ms paused, dim 80ms linear both;",
    "animation: back 120ms ease both;",
    "animation: both 100ms linear reverse both, back 90ms linear 60ms;",
    "animation: twice 100ms linear both;",
    "animation: twice 100ms linear -40ms paused;",
    "animation: twice 90ms linear infinite alternate, dim 60ms linear;",
    "animation: ems 120ms linear forwards, size 80ms linear;",
];

/// The slots of one element's style, each an index into its table.
const TABLES: [&[&str]; 7] = [
    &CLASSES,
    &SIZES,
    &COLOURS,
    &WIDTHS,
    &DISPLAYS,
    &TRANSITIONS,
    &ANIMATIONS,
];
const CLASS: usize = 0;
const SIZE: usize = 1;
const COLOUR: usize = 2;
const WIDTH: usize = 3;
const TRANSITION: usize = 5;
const ANIMATION: usize = 6;

/// At `step`, `slot` of the parent or the child becomes `value`.
#[derive(Clone, Copy)]
struct Change {
    step: usize,
    child: bool,
    slot: usize,
    value: usize,
}

impl std::fmt::Debug for Change {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let who = if self.child { "child" } else { "parent" };
        let slot = [
            "class",
            "size",
            "colour",
            "width",
            "display",
            "transition",
            "animation",
        ];
        let value = TABLES[self.slot][self.value];
        let at = self.step as f64 * STEP_MS;
        write!(f, "{at} ms {who} {} = {value:?}", slot[self.slot])
    }
}

#[derive(Clone)]
struct Script {
    changes: Vec<Change>,
    /// `None`: `sparse` ticks when due. Else at the steps marked.
    ticks: Option<Vec<bool>>,
}

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn script(seed: u64) -> Script {
    let mut rng = Rng(seed);
    let due = seed.is_multiple_of(2);
    let mut changes = Vec::new();
    // The first changes are the starting styles.
    for _ in 0..3 + rng.below(3) {
        changes.push((0, rng.below(4) == 0));
    }
    for _ in 0..3 + rng.below(8) {
        changes.push((1 + rng.below(STEPS - 15), rng.below(3) == 0));
    }
    changes.sort_by_key(|c| c.0);
    let changes = changes
        .into_iter()
        .map(|(step, child)| {
            // Weighted to transitions and animations.
            let slot = match rng.below(12) {
                n @ 0..7 => n,
                7..9 => TRANSITION,
                _ => 6,
            };
            let mut value = rng.below(TABLES[slot].len());
            if child && slot == TRANSITION && !due {
                value = 0;
            }
            Change {
                step,
                child,
                slot,
                value,
            }
        })
        .collect();
    let ticks = (!due).then(|| (0..STEPS).map(|_| rng.below(5) == 0).collect());
    Script { changes, ticks }
}

/// A child that transitions, under a parent whose animation or transition its
/// inherited values come from, and a few changes to both close together.
fn restless(seed: u64) -> Script {
    // `hue`, `size` and both, which fill: their samples stay.
    const FILLS: [usize; 4] = [2, 2, 7, 15];
    const ALL_FOR_LONG: usize = 9;
    const LETTER_SPACING: usize = 4;
    let mut rng = Rng(seed);
    let mut changes = Vec::new();
    let mut change = |step, child, slot, value| {
        changes.push(Change {
            step,
            child,
            slot,
            value,
        });
    };
    let any = |rng: &mut Rng, slot: usize| rng.below(TABLES[slot].len());
    if rng.below(3) > 0 {
        change(0, false, ANIMATION, FILLS[rng.below(FILLS.len())]);
    } else {
        change(0, false, TRANSITION, any(&mut rng, TRANSITION));
    }
    let own = match rng.below(4) {
        0 => any(&mut rng, TRANSITION),
        _ => ALL_FOR_LONG,
    };
    change(0, true, TRANSITION, own);
    for slot in [SIZE, COLOUR, WIDTH] {
        change(0, true, slot, any(&mut rng, slot));
    }
    // The child sets out, and before it is there its parent changes: half the
    // time in a way that restyles the child by inheritance alone.
    let from = 8 + rng.below(5);
    let slot = [SIZE, COLOUR, COLOUR, CLASS][rng.below(4)];
    let value = rng.below(2) * any(&mut rng, slot);
    change(from, true, slot, value);
    let then = from + 1 + rng.below(20);
    if rng.below(2) == 0 {
        change(then, false, SIZE, LETTER_SPACING);
    } else {
        let slot = rng.below(TRANSITION);
        change(then, false, slot, any(&mut rng, slot));
    }
    for _ in 0..rng.below(3) {
        let slot = rng.below(TRANSITION);
        let step = from + rng.below(24);
        change(step, rng.below(2) == 0, slot, any(&mut rng, slot));
    }
    changes.sort_by_key(|c| c.step);
    Script {
        changes,
        ticks: None,
    }
}

/// `div.p > div > div > text`: the parent, a child, a grandchild.
struct Twin {
    doc: RinchDocument,
    nodes: [NodeId; 3],
    /// Each of the parent's and the child's slots.
    slots: [[usize; 7]; 2],
}

/// What a node shows: colour, `font-size`, and its box.
type Shown = ([u8; 4], f32, [f32; 4]);

impl Twin {
    fn new(first: &[Change]) -> Self {
        Self::with(first, true)
    }

    /// Without the grandchild if not `nested`: a child with nothing but text
    /// is not cascaded for its own `color`.
    fn with(first: &[Change], nested: bool) -> Self {
        let mut doc = RinchDocument::new();
        doc.set_animation_clock_ms(Some(T0));
        doc.load_css(CSS);
        let nodes = [(); 3].map(|()| doc.create_element("div"));
        let mut twin = Self {
            doc,
            nodes,
            slots: [[0; 7]; 2],
        };
        twin.apply(first, true);
        let text = twin.doc.create_text("label");
        twin.doc.append_child(nodes[1 + usize::from(nested)], text);
        if nested {
            twin.doc.append_child(nodes[1], nodes[2]);
        }
        twin.doc.append_child(nodes[0], nodes[1]);
        let body = twin.doc.body();
        twin.doc.append_child(body, nodes[0]);
        twin.layout();
        twin
    }

    fn layout(&mut self) {
        self.doc.resolve_layout(800.0, 600.0);
    }

    fn at(&mut self, step: usize) {
        let now = T0 + step as f64 * STEP_MS;
        self.doc.set_animation_clock_ms(Some(now));
    }

    fn tick(&mut self) {
        self.doc.tick_transitions();
        self.doc.tick_animations();
        self.layout();
    }

    /// As the shell asks it: the turn after a frame that drew ticks again.
    fn due(&self, step: usize) -> bool {
        let now = T0 + step as f64 * STEP_MS;
        self.doc.animation_tick_drew()
            || self
                .doc
                .animation_next_tick_due_ms()
                .is_some_and(|due| due <= now)
    }

    fn apply(&mut self, changes: &[Change], all: bool) {
        let mut touched = [all; 2];
        for c in changes {
            self.slots[usize::from(c.child)][c.slot] = c.value;
            touched[usize::from(c.child)] = true;
        }
        for (i, base) in ["p", ""].into_iter().enumerate() {
            if !touched[i] {
                continue;
            }
            let slots = self.slots[i];
            let class = format!("{base} {}", CLASSES[slots[CLASS]]);
            let style: String = (1..7).map(|s| TABLES[s][slots[s]]).collect();
            self.doc.set_attribute(self.nodes[i], "class", class.trim());
            self.doc.set_attribute(self.nodes[i], "style", &style);
        }
    }

    fn force(&mut self) {
        self.doc.recompute_node_styles_recursive(self.nodes[0].0);
        self.layout();
    }

    /// Whether node `i` is inside a `display: none` box, or is one.
    fn hidden(&self, i: usize) -> bool {
        (0..=i.min(1)).any(|n| DISPLAYS[self.slots[n][4]].contains("none"))
    }

    fn shown(&self, i: usize) -> Shown {
        let node = self.doc.tree.get(self.nodes[i].0).unwrap();
        let c = node.computed_style.color.map(|c| c.to_rgba8());
        let c = c.map_or([0; 4], |c| [c.r, c.g, c.b, c.a]);
        let l = &node.layout;
        (
            c,
            node.computed_style.font_size,
            [l.x, l.y, l.width, l.height],
        )
    }

    /// An inherited value that is not the parent's, though the element
    /// declares none.
    fn broken_inheritance(&self) -> Option<String> {
        // One that lost its `transition` declaration plays out what runs.
        let transitions = &self.doc.tree.animations.active_transitions;
        let child_plain = self.slots[1] == [0; 7] && !transitions.contains_key(&self.nodes[1].0);
        for i in 1..3 {
            if (i == 1 && !child_plain) || self.hidden(i) {
                continue;
            }
            let (up, own) = (self.shown(i - 1), self.shown(i));
            if differ(&(up.0, up.1, own.2), &own) {
                return Some(format!(
                    "node {i} has {:?} {}px, its parent {:?} {}px",
                    own.0, own.1, up.0, up.1
                ));
            }
        }
        None
    }
}

/// The first element whose style, once all of `script` is over, is not the one
/// a document built with the last styles has. An animation without an end is
/// taken off at the last step, and so is a paused one, which stands where its
/// `animation-name` had got to before it was paused.
fn settles_elsewhere(script: &Script) -> Option<String> {
    [false, true]
        .into_iter()
        .find_map(|nested| settles_elsewhere_with(script, nested))
}

fn settles_elsewhere_with(script: &Script, nested: bool) -> Option<String> {
    let of = |step: usize| -> Vec<Change> {
        let here = script.changes.iter().filter(|c| c.step == step);
        here.copied().collect()
    };
    let mut twin = Twin::with(&of(0), nested);
    for step in 1..37 {
        twin.at(step);
        twin.tick();
        let changes = of(step);
        if !changes.is_empty() {
            // An event between two ticks: what runs is not where it shows.
            let between = T0 + (step as f64 + 0.5) * STEP_MS;
            twin.doc.set_animation_clock_ms(Some(between));
            twin.apply(&changes, false);
            twin.layout();
        }
    }
    for slots in &mut twin.slots {
        let animation = ANIMATIONS[slots[ANIMATION]];
        if animation.contains("infinite") || animation.contains("paused") {
            slots[ANIMATION] = 0;
        }
    }
    let last = twin.slots;
    twin.apply(&[], true);
    let settle = |twin: &mut Twin| {
        twin.layout();
        (4..15).for_each(|tenths| {
            twin.at(10 * tenths);
            twin.tick();
        });
    };
    settle(&mut twin);
    if !twin.doc.tree.animations.active_transitions.is_empty() {
        return Some("a transition still runs".into());
    }
    let mut built = Twin::with(&[], nested);
    built.slots = last;
    // Its styles are there before anything can transition.
    built.slots.iter_mut().for_each(|s| s[TRANSITION] = 0);
    built.apply(&[], true);
    settle(&mut built);
    for n in 0..2 + usize::from(nested) {
        let style = |t: &Twin| {
            let node = t.doc.tree.get(t.nodes[n].0).unwrap();
            format!("{:#?}", node.computed_style)
        };
        let (is, should) = (style(&twin), style(&built));
        let mut lines = is.lines().zip(should.lines());
        if let Some((is, should)) = lines.find(|(a, b)| a != b) {
            return Some(format!(
                "nested {nested}, node {n}: {} for {}",
                is.trim(),
                should.trim()
            ));
        }
    }
    None
}

/// More apart than the drift a tick may leave: a colour step, the cascade's
/// 1/64 px, and a quarter pixel for each box edge, with their sums.
fn differ(a: &Shown, b: &Shown) -> bool {
    let colour = a.0.iter().zip(&b.0).any(|(a, b)| a.abs_diff(*b) > 2);
    let box_moved = a.2.iter().zip(&b.2).any(|(a, b)| (a - b).abs() > 1.0);
    colour || (a.1 - b.1).abs() > 0.1 || box_moved
}

/// The first thing wrong in `script`, or `None`.
fn run(script: &Script) -> Option<String> {
    let at = |step: usize| -> Vec<Change> {
        let here = script.changes.iter().filter(|c| c.step == step);
        here.copied().collect()
    };
    let mut twins = [(); 3].map(|()| Twin::new(&at(0)));
    // The next turn of the loop, which every restyle gets.
    twins.iter_mut().for_each(Twin::tick);
    for step in 1..STEPS {
        let changes = at(step);
        for (i, twin) in twins.iter_mut().enumerate() {
            twin.at(step);
            let ticks = i != 1
                || !changes.is_empty()
                || match &script.ticks {
                    None => twin.due(step),
                    Some(ticks) => ticks[step] || step == STEPS - 1,
                };
            if ticks {
                twin.tick();
            }
            if !changes.is_empty() {
                twin.apply(&changes, false);
                twin.layout();
            }
            if i == 2 {
                twin.force();
            }
            if !changes.is_empty() {
                twin.tick();
            }
        }
        // Between its ticks, the second kind of `sparse` shows an old frame.
        let sampled = changes.len() + usize::from(step == STEPS - 1) > 0
            || script.ticks.as_ref().is_none_or(|t| t[step]);
        for (name, i) in [("dense", 0), ("sparse", 1), ("forced", 2)] {
            if i == 1 && !sampled {
                continue;
            }
            let ms = step as f64 * STEP_MS;
            if let Some(what) = twins[i].broken_inheritance() {
                return Some(format!("{ms} ms, {name}: {what}"));
            }
            for n in 0..3 {
                let (a, b) = (twins[0].shown(n), twins[i].shown(n));
                if !twins[0].hidden(n) && differ(&a, &b) {
                    return Some(format!("{ms} ms, node {n}: dense {a:?}, {name} {b:?}"));
                }
            }
        }
    }
    None
}

type Check = fn(&Script) -> Option<String>;

/// `script` without the changes it fails without.
fn shortest(mut script: Script, run: Check) -> Script {
    loop {
        let shorter = (0..script.changes.len()).find_map(|i| {
            let mut s = script.clone();
            s.changes.remove(i);
            run(&s).map(|_| s)
        });
        match shorter {
            Some(s) => script = s,
            None => return script,
        }
    }
}

fn check(script: fn(u64) -> Script, run: Check, by_default: std::ops::Range<u64>) {
    let seeds = match std::env::var("SPARSE_TICK_SEEDS") {
        Ok(range) => {
            let (from, to) = range.split_once(':').expect("<first>:<end>");
            from.parse().unwrap()..to.parse().unwrap()
        }
        Err(_) => by_default,
    };
    let mut failed = Vec::new();
    for seed in seeds.clone() {
        let s = script(seed);
        if run(&s).is_none() {
            continue;
        }
        if failed.len() < 12 {
            let s = shortest(s, run);
            let ticked = if s.ticks.is_none() {
                "when due"
            } else {
                "at some steps"
            };
            println!("seed {seed}, sparse ticked {ticked}: {}", run(&s).unwrap());
            s.changes.iter().for_each(|c| println!("    {c:?}"));
        }
        failed.push(seed);
    }
    assert!(
        failed.is_empty(),
        "{} of {seeds:?} fail; the first: {:?}",
        failed.len(),
        &failed[..failed.len().min(12)]
    );
}

#[test]
fn a_document_shows_the_same_however_often_it_is_ticked_or_restyled() {
    check(script, run, 0..40);
}

#[test]
fn once_all_is_over_a_document_shows_what_its_rules_give() {
    check(restless, settles_elsewhere, 0..150);
}
