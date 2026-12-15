//! #763 — `animation-play-state: paused` stops the animation's clock, and it
//! must stop the app's too.
//!
//! A paused `@keyframes` animation keeps its `ActiveAnimation` entry, and has
//! to: its frozen sample is written into `computed_style` on every cascade, and
//! that is what makes it *look* paused rather than un-animated
//! (`display_none_animation_tests::a_paused_animation_on_a_rendered_box_is_untouched`
//! pins that the entry survives a re-cascade). But `tick_animations` used to
//! count that entry as running — `is_complete` answers `false` for anything
//! paused — and re-apply its frozen sample every tick, marking the node dirty
//! as though it had moved. The desktop frame clock schedules another frame on
//! either, so a paused spinner rendered at full rate, forever, with nothing on
//! screen moving. The same symptom #747 fixed for a hidden element, by a
//! different route.
//!
//! This file pins the rinch-dom half: what `tick_animations` answers and what
//! it leaves dirty. `crates/rinch/src/app/tests/paused_animation_frames_tests.rs`
//! pins the frame clock itself, both of its readers (the redraw request and
//! K23's "was there anything to tick").
//!
//! Every animation whose tick answer is asserted `false` is paused before it
//! could end, so every `false` is the pause, never a timeout.
//!
//! The pre-pass narrowing has a price this file also pins: the tick used to be
//! the only thing that re-measured a paused typography animation's text, by
//! re-measuring it every frame. The cascade that writes a paused sample now does
//! it once (`a_class_that_adds_a_paused_font_size_animation_measures_its_text`,
//! `pausing_after_a_tick_that_sampled_the_base_size_measures_the_paused_size`,
//! both found by the review of #779).
//! Every resolve runs at one viewport size: a change of more than half a pixel
//! re-cascades the whole document, which is a second route to every answer
//! here (see `display_none_animation_tests::VP`).
//!
//! # Mutants, and what kills each
//!
//! Measured: each mutant applied to the committed source, `cargo test -p
//! rinch-dom -p rinch --no-fail-fast` run against it (86 result lines, the
//! unmutated control green), the source restored from the commit. "shell" names
//! fixtures in `crates/rinch/src/app/tests/paused_animation_frames_tests.rs`; "filled"
//! names fixtures in `filled_animation_frame_tests.rs`. Round 1 is PR #779 as
//! first opened; round 2 is its review.
//!
//! | mutant | killed by |
//! |---|---|
//! | `main`: a paused entry counts as running | 13, including `a_paused_animation_asks_for_no_frames`, `resuming_a_paused_animation_asks_for_frames_again`, `a_resumed_animation_continues_from_where_it_was_paused`, `an_animation_paused_inside_its_delay_keeps_its_place`, and 4 in the shell |
//! | a paused entry is **dropped** by the tick instead of kept quiet | round 1: 4 — `a_paused_animation_asks_for_no_frames`, `two_animations_on_one_node_one_paused_still_ask_for_frames`, `a_resumed_animation_continues_from_where_it_was_paused`, shell `a_paused_animation_lets_the_app_go_idle` |
//! | a paused entry is kept **only while it yields values** | `an_animation_paused_inside_its_delay_keeps_its_place`, **alone** |
//! | the tick still re-applies a paused sample **and marks the node dirty** | round 1: 4 — `a_paused_animation_leaves_the_tree_clean_after_a_tick` and 3 in the shell |
//! | the text-measure pre-pass re-measures paused animations | 5: `a_paused_font_size_animation_does_not_invalidate_layout`, both block-text fixtures, the panel fixture, shell `a_paused_animation_owes_the_android_loop_no_frame` |
//! | **heal the measure by spinning**: that pre-pass, and no re-measure in the cascade | 6 (run before the inline-block fixture existed): `a_class_that_adds_a_paused_font_size_animation_measures_its_text`, `pausing_after_a_tick_that_sampled_the_base_size_measures_the_paused_size`, the panel fixture, `a_paused_font_size_animation_does_not_invalidate_layout`, shell `a_paused_animation_owes_the_android_loop_no_frame`, filled `a_finished_font_size_fill_owes_no_layout` |
//! | the cascade does not re-measure an animated typography sample | 3: both block-text fixtures, `a_paused_font_size_animation_on_a_span_resizes_its_inline_block` |
//! | …re-runs Taffy but does not invalidate the text measure | `a_paused_font_size_animation_on_a_span_resizes_its_inline_block`, **alone** |
//! | …invalidates the text measure but does not re-run Taffy | 3: both block-text fixtures and the inline-block one |
//! | `restart_animations_in_subtree` does not re-measure | `a_paused_font_size_animation_in_a_panel_shown_inline_resizes_its_inline_block`, **alone**: measured, the inline route comes back 318x80 against a 159x40 reference while the **class** route stays green, because only the inline route reaches the span through the walk. It survived every fixture until #784's hole was closed, because until then neither route re-measured text inside an atomic inline |
//! | `mark_atomic_inline_dirty` returns early on an `ifc_dirty` pass (#784, as found) | 2: that fixture and `showing_a_panel_that_also_shrinks_its_text_remeasures_the_inline_block` |
//! | the tick answers `false` whenever anything is paused | round 1: 2 — `a_running_animation_beside_a_paused_one_still_asks_for_frames`, `two_animations_on_one_node_one_paused_still_ask_for_frames` |
//! | a node's entries are judged by its **first** animation only | round 1: 2 — `two_animations_on_one_node_one_paused_still_ask_for_frames`, `a_finished_transition_does_not_displace_a_paused_sample` |
//! | the tick **skips** a paused animation instead of re-applying its sample | round 1: `a_finished_transition_does_not_displace_a_paused_sample`, **alone** |
//! | resuming does not move the start time (the clock jumps the pause) | round 1: `a_resumed_animation_continues_from_where_it_was_paused`, **alone** |
//! | resuming restarts the animation from t=0 | 3: `a_resumed_animation_continues_from_where_it_was_paused`, `an_animation_paused_inside_its_delay_keeps_its_place`, shell `a_loader_in_a_closed_drawer_idles_and_resumes_where_it_paused` |

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

/// `width` and `height` are the animated properties because they affect layout,
/// which is the dirtying a re-applied sample does that is easiest to see.
const CSS: &str = "
    @keyframes k763-grow { from { width: 40px; } to { width: 100px; } }
    @keyframes k763-tall { from { height: 10px; } to { height: 100px; } }
    @keyframes k763-type { from { font-size: 10px; } to { font-size: 30px; } }
    @keyframes k763-slide { from { width: 0px; } to { width: 10000px; } }

    .box  { width: 10px; height: 10px; font-size: 16px; line-height: 20px; }
    .spin { animation: k763-grow 1000s linear infinite; }
    .held { animation: k763-grow 1000s linear infinite paused; }
    .both { animation: k763-grow 1000s linear infinite, k763-tall 1000s linear infinite;
            animation-play-state: paused, running; }
    .type-held { animation: k763-type 1000s linear infinite paused; }
    .slide { animation: k763-slide 10000ms linear infinite; }
    .slide--held { animation-play-state: paused; }
    .eased { transition: width 60ms linear; }
    .narrow { width: 20px; }
";

const VP: (f32, f32) = (800.0, 600.0);

/// The pinned animation clock (#2267). Every document here is pinned before
/// its first cascade, and time passes only by `advance_animation_clock_ms`,
/// so a sample is taken at exactly the time a test says.
const CLOCK_MS: f64 = 1_000_000.0;

fn animations(doc: &RinchDocument, node: NodeId) -> usize {
    doc.tree
        .animations
        .active_animations
        .get(&node.0)
        .map(|v| v.len())
        .unwrap_or(0)
}

/// The node's computed `width` in px, or `None` when it is not a length.
fn width_px(doc: &RinchDocument, node: NodeId) -> Option<f32> {
    match doc.tree.get(node.0)?.computed_style.width {
        rinch_dom::computed_style::DimensionValue::Length(px) => Some(px),
        _ => None,
    }
}

/// A document with one `div.box` per class list, laid out once with the clock
/// armed. Returns the boxes in the order given.
fn mount(classes: &[&str]) -> (RinchDocument, Vec<NodeId>) {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(CLOCK_MS));
    doc.load_css(CSS);
    let body = doc.body();
    let boxes = classes
        .iter()
        .map(|class| {
            let node = doc.create_element("div");
            doc.set_attribute(node, "class", class);
            let text = doc.create_text("text");
            doc.append_child(node, text);
            doc.append_child(body, node);
            node
        })
        .collect();
    doc.tree.animations.transitions_enabled = true;
    doc.resolve_layout(VP.0, VP.1);
    (doc, boxes)
}

/// The control every `false` and every "clean" below rests on: a running
/// animation asks for frames, and its tick dirties the node it moved. Kills
/// nothing on its own and passes on `main`.
#[test]
fn a_running_animation_asks_for_frames() {
    let (mut doc, boxes) = mount(&["box spin"]);
    assert_eq!(animations(&doc, boxes[0]), 1, "precondition: registered");
    // The first tick starts the animation at its first sample, which the
    // cascade already wrote. A tick draws only a sample that is drawn
    // differently (#3318): at 0.06 px a second, 10 s moves it 0.6 px.
    doc.tick_animations();
    doc.set_animation_clock_ms(Some(CLOCK_MS + 10_000.0));
    let _ = doc.take_dirty_nodes();
    doc.tree.damage.paint_dirty_nodes.clear();
    doc.tree.get_mut(boxes[0].0).unwrap().dirty = rinch_dom::DirtyFlags::empty();

    assert!(doc.tick_animations(), "a moving clock needs another frame");
    assert!(
        doc.tree.invalidation.dirty_nodes.contains(&boxes[0].0)
            && !doc.tree.damage.paint_dirty_nodes.is_empty(),
        "and a running `width` animation dirties its node on a tick — without \
         this, `a_paused_animation_leaves_the_tree_clean_after_a_tick` would \
         also pass against a tick that never dirties anything"
    );
    assert!(
        doc.tree
            .get(boxes[0].0)
            .unwrap()
            .dirty
            .contains(rinch_dom::DirtyFlags::LAYOUT),
        "and flags the node itself"
    );
}

/// The issue's probe, verbatim: `.held { animation: … infinite paused }` —
/// after resolve there is one entry, and the tick has nothing to advance.
///
/// The entry and its frozen sample must both survive the tick: the fix is to
/// stop *counting* a paused animation, not to stop *having* one.
#[test]
fn a_paused_animation_asks_for_no_frames() {
    let (mut doc, boxes) = mount(&["box held"]);
    let held = boxes[0];
    assert_eq!(animations(&doc, held), 1, "precondition: registered");
    assert_eq!(
        width_px(&doc, held),
        Some(40.0),
        "precondition: the cascade wrote the frozen sample (t=0 of 40px→100px), \
         which is off the box's own 10px"
    );

    for round in 0..3 {
        assert!(
            !doc.tick_animations(),
            "round {round}: a paused animation has nothing to advance, so it \
             must not ask the shell for another frame"
        );
    }

    assert_eq!(
        animations(&doc, held),
        1,
        "the entry stays — it is what keeps the box looking paused"
    );
    assert_eq!(
        doc.tree.animations.active_animations[&held.0][0].play_state,
        rinch_dom::animation::AnimationPlayState::Paused,
        "and it is still the paused one"
    );
    assert_eq!(width_px(&doc, held), Some(40.0), "still showing its sample");
}

/// A paused sample is already in `computed_style` — the cascade put it there —
/// so a tick that re-applies it has changed nothing and must not say it did.
///
/// `width` affects layout, so a tick that marked the node dirty would put it in
/// `dirty_nodes`, which the desktop frame clock resolves and repaints: a
/// redraw per frame by the second route, even with the tick answering `false`.
#[test]
fn a_paused_animation_leaves_the_tree_clean_after_a_tick() {
    let (mut doc, boxes) = mount(&["box held"]);
    let held = boxes[0];
    // What the shell does after a resolve: it takes the mutated-node set, and a
    // paint drains the repaint queue.
    let _ = doc.take_dirty_nodes();
    doc.tree.damage.paint_dirty_nodes.clear();
    assert!(
        !doc.tree.invalidation.layout_dirty,
        "precondition: the resolve left nothing to do"
    );
    // A resolve does not clear a node's own flags; clear them here so that
    // anything the tick sets is visible.
    doc.tree.get_mut(held.0).unwrap().dirty = rinch_dom::DirtyFlags::empty();

    doc.tick_animations();

    assert!(
        doc.tree.invalidation.dirty_nodes.is_empty(),
        "a paused `width` animation dirtied layout on a tick: {:?}",
        doc.tree.invalidation.dirty_nodes
    );
    assert!(
        !doc.tree.invalidation.layout_dirty,
        "nor may it set `layout_dirty`"
    );
    assert!(
        doc.tree.damage.paint_dirty_nodes.is_empty(),
        "nor queue a repaint of a box that did not change: {:?}",
        doc.tree.damage.paint_dirty_nodes
    );
    assert_eq!(
        doc.tree.get(held.0).unwrap().dirty,
        rinch_dom::DirtyFlags::empty(),
        "nor flag the node itself"
    );
}

/// `font-size` is a text-measure property, and `RinchDocument::tick_animations`
/// invalidates the text measure of every node animating one *before* the tick
/// (#678) — setting `layout_dirty`, which the desktop wake and the Android loop
/// both read as "a frame is owed". A frozen font size re-wraps nothing.
#[test]
fn a_paused_font_size_animation_does_not_invalidate_layout() {
    let (mut doc, boxes) = mount(&["box type-held"]);
    assert_eq!(animations(&doc, boxes[0]), 1, "precondition: registered");
    assert!(!doc.tree.invalidation.layout_dirty, "precondition: clean");

    assert!(!doc.tick_animations(), "nothing to advance");
    assert!(
        !doc.tree.invalidation.layout_dirty,
        "a paused `font-size` animation re-measured text on a tick"
    );
}

/// Pausing one animation must not silence another.
#[test]
fn a_running_animation_beside_a_paused_one_still_asks_for_frames() {
    let (mut doc, boxes) = mount(&["box held", "box spin"]);
    assert_eq!(
        animations(&doc, boxes[0]),
        1,
        "precondition: held registered"
    );
    assert_eq!(
        animations(&doc, boxes[1]),
        1,
        "precondition: spin registered"
    );
    assert!(
        doc.tick_animations(),
        "one paused box does not make the whole document still"
    );
    assert!(doc.tick_animations(), "on every tick, not just the first");
}

/// Two animations on **one** node, the paused one listed first — so a tick that
/// judged a node by its first entry, or by "any paused", goes quiet here.
#[test]
fn two_animations_on_one_node_one_paused_still_ask_for_frames() {
    let (mut doc, boxes) = mount(&["box both"]);
    let both = boxes[0];
    assert_eq!(animations(&doc, both), 2, "precondition: both registered");
    assert_eq!(
        doc.tree.animations.active_animations[&both.0][0].play_state,
        rinch_dom::animation::AnimationPlayState::Paused,
        "precondition: the paused one is first"
    );
    assert!(
        doc.tick_animations(),
        "the running `height` animation on the same node still needs frames"
    );
    assert_eq!(animations(&doc, both), 2, "and neither entry was dropped");
}

/// Resuming schedules frames again. The half of the fix that is easy to lose:
/// a tick that went quiet for a paused entry must come back once it runs.
#[test]
fn resuming_a_paused_animation_asks_for_frames_again() {
    let (mut doc, boxes) = mount(&["box held"]);
    let node = boxes[0];
    assert!(!doc.tick_animations(), "precondition: paused and quiet");

    doc.set_attribute(node, "class", "box spin");
    doc.resolve_layout(VP.0, VP.1);

    assert_eq!(animations(&doc, node), 1, "the same entry, resumed");
    assert_eq!(
        doc.tree.animations.active_animations[&node.0][0].play_state,
        rinch_dom::animation::AnimationPlayState::Running,
        "and it is running now"
    );
    assert!(doc.tick_animations(), "so the frames come back");
}

/// A paused animation resumed later continues from its frozen time — it
/// neither jumps the pause nor starts over.
///
/// `k763-slide` is 0px→10000px over 10000ms, linear, so its `width` in px *is*
/// its elapsed time in ms. The animation runs for 80ms before it is
/// paused (the clock is pinned, so exactly 80ms), which keeps the frozen sample off zero — at zero, "resume from where
/// it was" and "restart from t=0" are the same answer.
#[test]
fn a_resumed_animation_continues_from_where_it_was_paused() {
    let (mut doc, boxes) = mount(&["box slide"]);
    let node = boxes[0];
    doc.advance_animation_clock_ms(80.0);

    doc.set_attribute(node, "class", "box slide slide--held");
    doc.resolve_layout(VP.0, VP.1);
    let frozen = width_px(&doc, node).expect("a length");
    assert_eq!(frozen, 80.0, "precondition: paused after 80ms of running");

    doc.advance_animation_clock_ms(150.0);
    assert!(!doc.tick_animations(), "paused, so nothing to advance");
    assert_eq!(
        width_px(&doc, node),
        Some(frozen),
        "and 150ms later it has not moved"
    );

    doc.set_attribute(node, "class", "box slide");
    doc.resolve_layout(VP.0, VP.1);
    assert!(doc.tick_animations(), "running again");
    let resumed = width_px(&doc, node).expect("a length");

    // The resuming tick reads the same pinned time as the resuming cascade, so
    // no running time has passed since: a resume is exactly where it paused.
    // A restart reads 0px; a clock that jumped the pause reads 230px.
    assert_eq!(
        resumed, frozen,
        "resumed at {resumed}px against a pause at {frozen}px: below is a \
         restart, above counts the 150ms spent paused as running time"
    );
}

/// The tick still re-applies a paused sample — it only stops *counting* it and
/// *dirtying* for it.
///
/// Skipping a paused entry outright would look equivalent, since the cascade
/// already wrote the sample, and it is not: a transition on the same property
/// writes `computed_style` from its own tick, and the one that **finishes**
/// writes its end value there. The animation tick runs after it, and a paused
/// animation re-applying its sample is what puts the value back to what the
/// cascade says it is. Skipped, the box would sit at the transition's end value
/// until something unrelated re-cascaded it.
///
/// The transition has to be running **before** the animation starts: a base
/// change under an animation that already drives `width` starts no transition
/// at all (#2059; Chrome 157 lists only the `CSSAnimation`, and that is
/// `no_transition_starts_on_a_property_an_animation_drives`).
#[test]
fn a_finished_transition_does_not_displace_a_paused_sample() {
    let (mut doc, boxes) = mount(&["box eased"]);
    let node = boxes[0];

    // The base width changes, so a `width` transition starts; the paused
    // animation is added while it runs, and its sample goes on top.
    doc.set_attribute(node, "class", "box eased narrow");
    doc.resolve_layout(VP.0, VP.1);
    assert_eq!(
        doc.tree
            .animations
            .active_transitions
            .get(&node.0)
            .map(|t| t.len()),
        Some(1),
        "precondition: a `width` transition is running"
    );
    doc.set_attribute(node, "class", "box eased narrow held");
    doc.resolve_layout(VP.0, VP.1);
    assert_eq!(
        doc.tree
            .animations
            .active_transitions
            .get(&node.0)
            .map(|t| t.len()),
        Some(1),
        "precondition: the transition is still running"
    );
    assert_eq!(
        width_px(&doc, node),
        Some(40.0),
        "precondition: and the cascade shows the paused sample"
    );

    doc.advance_animation_clock_ms(120.0);
    doc.tick_transitions();
    assert_eq!(
        width_px(&doc, node),
        Some(20.0),
        "precondition: the finishing transition tick wrote its end value — \
         so what follows is the animation tick's doing, not a fixed point"
    );

    assert!(!doc.tick_animations(), "paused, so no frame");
    assert_eq!(
        width_px(&doc, node),
        Some(40.0),
        "a paused animation's tick put its sample back over the transition's \
         end value, as the cascade has it"
    );
}

// ── A paused typography animation is measured in the font it shows ───────────

/// Eight words in a 120px box, so a font-size change re-wraps them into a very
/// different number of lines. `line-height` is a **number**, so the line box
/// scales with the font and a stale measure shows up as a stale height.
const TEXT_CSS: &str = "
    @keyframes k763-big { from { font-size: 32px; } to { font-size: 48px; } }
    @keyframes k763-hold { 0%, 30% { font-size: 16px; } 100% { font-size: 48px; } }
    body { margin: 0; }
    .tb { width: 120px; font-size: 16px; line-height: 1.25; }
    .bigheld { animation: k763-big 1000s linear infinite paused; }
    .hold { animation: k763-hold 1000ms linear 1 forwards; }
    .hold.p { animation-play-state: paused; }
";
const WORDS: &str = "aaaa bbbb cccc dddd eeee ffff gggg hhhh";

fn text_box(classes: &str, inline_font_size: Option<f32>) -> (RinchDocument, NodeId) {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(CLOCK_MS));
    doc.load_css(TEXT_CSS);
    let body = doc.body();
    let node = doc.create_element("div");
    doc.set_attribute(node, "class", classes);
    if let Some(px) = inline_font_size {
        doc.set_attribute(node, "style", &format!("font-size: {px}px"));
    }
    let text = doc.create_text(WORDS);
    doc.append_child(node, text);
    doc.append_child(body, node);
    doc.tree.animations.transitions_enabled = true;
    doc.resolve_layout(VP.0, VP.1);
    (doc, node)
}

fn font_size(doc: &RinchDocument, node: NodeId) -> f32 {
    doc.tree.get(node.0).unwrap().computed_style.font_size
}

fn box_height(doc: &RinchDocument, node: NodeId) -> f32 {
    doc.tree.get(node.0).unwrap().layout.height
}

/// The height the same box has when its font size is simply *declared* at
/// `px` — built in this process, so the comparison pins no font set.
fn reference_height(px: f32) -> f32 {
    let (doc, node) = text_box("tb", Some(px));
    box_height(&doc, node)
}

/// One frame the way the shell runs it: tick, hand off the dirty set, resolve.
fn frame(doc: &mut RinchDocument) -> bool {
    let answer = doc.tick_animations();
    let _ = doc.take_dirty_nodes();
    doc.resolve_layout(VP.0, VP.1);
    answer
}

/// A frame that must owe the shell nothing: the tick answers `false` **and**
/// leaves no layout pending. The second half is what a measure healed by
/// re-measuring on every tick fails — its tick answer is `false` too, but it
/// sets `layout_dirty` each time, which the desktop wake and the Android loop
/// both present for.
fn quiet_frame(doc: &mut RinchDocument, round: usize) {
    assert!(!doc.tick_animations(), "round {round}: no frame asked for");
    assert!(
        !doc.tree.invalidation.layout_dirty,
        "round {round}: and no layout left owing — the tick re-measured a paused \
         sample"
    );
    let _ = doc.take_dirty_nodes();
    doc.resolve_layout(VP.0, VP.1);
}

/// A class adds a **paused** `font-size` animation to a box that is already laid
/// out, and the text has to be measured in the font the box now shows.
///
/// The cascade decides whether the text measure is stale by comparing the old
/// style with the style *before* the animation writes its sample, so an
/// animated typography value never takes part. Before #763 the tick's
/// text-measure pre-pass re-measured every `font-size` animation on every tick,
/// which hid that — by spinning. With the pre-pass narrowed to running
/// animations, nothing measured a paused one at all: 16px text laid out under a
/// 32px style, for good.
///
/// Both halves are asserted, because each has a mutant that passes the other:
/// healing the measure by re-measuring paused animations on every tick gives
/// the right height and asks for frames forever; not measuring gives an idle
/// clock and the wrong height.
#[test]
fn a_class_that_adds_a_paused_font_size_animation_measures_its_text() {
    let (mut doc, node) = text_box("tb", None);
    let base = box_height(&doc, node);
    let reference = reference_height(32.0);
    assert!(
        (base - reference).abs() > 20.0,
        "precondition: 32px text wraps to a different height than 16px \
         ({base} vs {reference}), or this fixture tells nothing apart"
    );

    doc.set_attribute(node, "class", "tb bigheld");
    doc.resolve_layout(VP.0, VP.1);
    assert_eq!(
        font_size(&doc, node),
        32.0,
        "precondition: the sample is 32px"
    );
    assert_eq!(
        box_height(&doc, node),
        reference,
        "measured in the font it shows, on the very pass that paused it in"
    );

    for round in 0..3 {
        quiet_frame(&mut doc, round);
        assert_eq!(
            box_height(&doc, node),
            reference,
            "round {round}: and it stays"
        );
    }
}

/// The coincidence route: the last tick before the pause sampled exactly the
/// base font size, so the style the cascade compares against and the style it
/// resolves to agree — and the paused sample, taken later, does not.
///
/// `k763-hold` holds 16px (the base) for its first 300ms. The first tick lands
/// inside the hold, the pause lands 500ms in (the clock is pinned), at
/// 16 + 32 × 200/700 ≈ 25.14px.
#[test]
fn pausing_after_a_tick_that_sampled_the_base_size_measures_the_paused_size() {
    let (mut doc, node) = text_box("tb hold", None);
    frame(&mut doc);
    assert_eq!(
        font_size(&doc, node),
        16.0,
        "precondition: the last tick before the pause sampled the base size"
    );

    doc.advance_animation_clock_ms(500.0);
    doc.set_attribute(node, "class", "tb hold p");
    doc.resolve_layout(VP.0, VP.1);
    let paused = font_size(&doc, node);
    assert!(
        paused > 20.0,
        "precondition: paused off the base, at {paused}px"
    );

    let reference = reference_height(paused);
    assert_eq!(box_height(&doc, node), reference, "measured at {paused}px");
    for round in 0..3 {
        quiet_frame(&mut doc, round);
        assert_eq!(
            box_height(&doc, node),
            reference,
            "round {round}: and it stays"
        );
    }
}

// ── Paused inside its delay ──────────────────────────────────────────────────

/// An animation paused **inside its delay** yields no values (there is no
/// backwards fill), and must still be kept.
///
/// A tick that kept a paused entry only while it produced values would drop
/// this one, and the resume would mint a new animation whose delay starts over
/// — measured by the review of #779: 10px against 85px, 330ms after a resume.
/// The entry's start time is the deterministic spelling of the same thing: a
/// resumed animation's start is the resume minus the time it had already
/// spent, so it lies well before the resume; a re-minted one starts at it.
#[test]
fn an_animation_paused_inside_its_delay_keeps_its_place() {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(CLOCK_MS));
    doc.load_css(
        "
        @keyframes k763-slide { from { width: 0px; } to { width: 10000px; } }
        .box { width: 10px; height: 10px; font-size: 16px; line-height: 20px; }
        .dly { animation: k763-slide 10000ms linear 1 400ms; }
        .dly.p { animation-play-state: paused; }
    ",
    );
    let body = doc.body();
    let node = doc.create_element("div");
    doc.set_attribute(node, "class", "box dly");
    doc.append_child(body, node);
    doc.tree.animations.transitions_enabled = true;
    doc.resolve_layout(VP.0, VP.1);

    doc.advance_animation_clock_ms(150.0);
    doc.set_attribute(node, "class", "box dly p");
    doc.resolve_layout(VP.0, VP.1);
    let spent = doc.tree.animations.active_animations[&node.0][0]
        .paused_elapsed_ms
        .expect("precondition: paused");
    assert_eq!(
        spent, 150.0,
        "precondition: paused 150ms into the 400ms delay"
    );

    assert!(!doc.tick_animations(), "paused, so no frame");
    assert!(!doc.tick_animations(), "still none");
    assert_eq!(
        animations(&doc, node),
        1,
        "and the entry is kept although, inside its delay, it has no value"
    );

    // Time passes while it is paused, so the resume is not at the original
    // start plus `spent`: a resumed start is the resume minus `spent`, a
    // re-minted one is the resume itself.
    doc.advance_animation_clock_ms(70.0);
    doc.set_attribute(node, "class", "box dly");
    doc.resolve_layout(VP.0, VP.1);
    let resume = doc.animation_now_ms();
    let start = doc.tree.animations.active_animations[&node.0][0].start_time_ms;
    assert_eq!(
        start,
        resume - spent,
        "the resume kept the {spent}ms already spent in the delay"
    );
}

/// The restart walk's route to the same rule. A panel un-hidden by an
/// **inline** `display` re-cascades the panel alone, so the paused animation
/// inside it is started by `restart_animations_in_subtree` rather than by its
/// own cascade, and its text has to be measured in the sample that walk writes.
///
/// **This block of text does not discriminate the walk's own re-measure** —
/// deleting that loop leaves it green. That is not because the crossing
/// re-measures everything, which was this doc's earlier (false) claim: it is
/// because a block of text is reached by the structural pass, and text inside
/// an atomic inline is not (#784).
/// `a_paused_font_size_animation_in_a_panel_shown_inline_resizes_its_inline_block`
/// is the fixture that kills the deletion — the inline route, and only it.
///
/// The text is laid out in its base 16px first, then the panel is hidden, the
/// animation class is added while it is hidden (the node's own cascade runs, but
/// a hidden node starts nothing), and the panel is shown by an inline write.
#[test]
fn a_paused_font_size_animation_restarted_by_showing_its_panel_measures_its_text() {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(CLOCK_MS));
    doc.load_css(TEXT_CSS);
    let body = doc.body();
    let panel = doc.create_element("div");
    doc.append_child(body, panel);
    let node = doc.create_element("div");
    doc.set_attribute(node, "class", "tb");
    let text = doc.create_text(WORDS);
    doc.append_child(node, text);
    doc.append_child(panel, node);
    doc.tree.animations.transitions_enabled = true;
    doc.resolve_layout(VP.0, VP.1);
    let reference = reference_height(32.0);
    assert_ne!(
        box_height(&doc, node),
        reference,
        "precondition: laid out at 16px"
    );

    doc.set_style(panel, "display", "none");
    doc.resolve_layout(VP.0, VP.1);
    doc.set_attribute(node, "class", "tb bigheld");
    doc.resolve_layout(VP.0, VP.1);
    assert_eq!(
        animations(&doc, node),
        0,
        "precondition: hidden, so not started"
    );

    doc.set_style(panel, "display", "block");
    doc.resolve_layout(VP.0, VP.1);
    assert_eq!(
        animations(&doc, node),
        1,
        "precondition: the walk restarted it"
    );
    assert_eq!(
        font_size(&doc, node),
        32.0,
        "precondition: at its 32px sample"
    );
    assert_eq!(
        box_height(&doc, node),
        reference,
        "and the text is measured in that sample on the pass that showed it"
    );
    for round in 0..2 {
        quiet_frame(&mut doc, round);
        assert_eq!(
            box_height(&doc, node),
            reference,
            "round {round}: and it stays"
        );
    }
}

/// The half of the cascade's rule a block of text does not need: a paused
/// `font-size` animation on a `<span>` inside an `inline-block`.
///
/// The `inline-block` is an atomic inline, detached from its parent's Taffy
/// child list and sized by its own measure pass (#661), so neither a
/// `layout_dirty` compute on its own nor a text-measure invalidation on its own
/// resizes it — measured, each half alone leaves it at its 16px `79x20` against
/// a `159x40` reference. The block-text fixtures above cannot tell those halves
/// apart; this one needs both.
#[test]
fn a_paused_font_size_animation_on_a_span_resizes_its_inline_block() {
    const CSS: &str = "
        @keyframes k763-big { from { font-size: 32px; } to { font-size: 48px; } }
        body { margin: 0; }
        .ib { display: inline-block; }
        .tb { font-size: 16px; line-height: 1.25; }
        .tb.bigheld { animation: k763-big 1000s linear infinite paused; }
    ";
    fn build(inline: Option<&str>) -> (RinchDocument, NodeId, NodeId) {
        let mut doc = RinchDocument::new();
        doc.set_animation_clock_ms(Some(CLOCK_MS));
        doc.load_css(CSS);
        let body = doc.body();
        let ib = doc.create_element("div");
        doc.set_attribute(ib, "class", "ib");
        doc.append_child(body, ib);
        let span = doc.create_element("span");
        doc.set_attribute(span, "class", "tb");
        if let Some(style) = inline {
            doc.set_attribute(span, "style", style);
        }
        let text = doc.create_text("aaaa bbbb");
        doc.append_child(span, text);
        doc.append_child(ib, span);
        doc.tree.animations.transitions_enabled = true;
        doc.resolve_layout(VP.0, VP.1);
        (doc, ib, span)
    }
    fn size(doc: &RinchDocument, node: NodeId) -> (f32, f32) {
        let n = doc.tree.get(node.0).unwrap();
        (n.layout.width, n.layout.height)
    }

    let reference = {
        let (doc, ib, _) = build(Some("font-size: 32px"));
        size(&doc, ib)
    };
    let (mut doc, ib, span) = build(None);
    assert_ne!(
        size(&doc, ib),
        reference,
        "precondition: 16px is a smaller box"
    );

    doc.set_attribute(span, "class", "tb bigheld");
    doc.resolve_layout(VP.0, VP.1);
    assert_eq!(
        font_size(&doc, span),
        32.0,
        "precondition: at its 32px sample"
    );
    assert_eq!(
        size(&doc, ib),
        reference,
        "the inline-block is re-measured around the paused sample"
    );
    for round in 0..2 {
        quiet_frame(&mut doc, round);
        assert_eq!(size(&doc, ib), reference, "round {round}: and stays");
    }
}

// ── Text inside an atomic inline, reached by a `none` → rendered crossing ────

/// `panel > div.ib > span.tb`, the span's text inside an `inline-block`.
const ATOMIC_CSS: &str = "
    @keyframes k763-shrinkable { from { font-size: 32px; } to { font-size: 64px; } }
    body { margin: 0; }
    .panel--gone { display: none; }
    .panel--here { display: block; }
    .ib { display: inline-block; }
    .tb { font-size: 16px; line-height: 1.25; }
    .grows { animation: k763-shrinkable 60ms linear 1 forwards; }
    .p { animation-play-state: paused; }
    .big .tb { font-size: 64px; }
    .small .tb { font-size: 32px; }
";

fn atomic_inline_panel(
    span_class: &str,
    panel_class: &str,
) -> (RinchDocument, NodeId, NodeId, NodeId) {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(CLOCK_MS));
    doc.load_css(ATOMIC_CSS);
    let body = doc.body();
    let panel = doc.create_element("div");
    doc.set_attribute(panel, "class", panel_class);
    doc.append_child(body, panel);
    let ib = doc.create_element("div");
    doc.set_attribute(ib, "class", "ib");
    doc.append_child(panel, ib);
    let span = doc.create_element("span");
    doc.set_attribute(span, "class", span_class);
    let text = doc.create_text("aaaa bbbb");
    doc.append_child(span, text);
    doc.append_child(ib, span);
    doc.tree.animations.transitions_enabled = true;
    doc.resolve_layout(VP.0, VP.1);
    (doc, panel, ib, span)
}

fn ib_size(doc: &RinchDocument, node: NodeId) -> (f32, f32) {
    let n = doc.tree.get(node.0).unwrap();
    (n.layout.width, n.layout.height)
}

/// The size that `inline-block` has when the span's font size is declared.
fn atomic_inline_reference(px: f32) -> (f32, f32) {
    let (mut doc, _panel, ib, span) = atomic_inline_panel("tb", "panel--here");
    doc.set_attribute(span, "style", &format!("font-size: {px}px"));
    doc.resolve_layout(VP.0, VP.1);
    ib_size(&doc, ib)
}

/// A paused `font-size` animation on a span inside an `inline-block`, in a panel
/// that is hidden and shown again — the box has to be measured in the font the
/// show pass gives it, which is **smaller** than the one it was measured in.
///
/// The measure of an atomic inline is Taffy's, cached against a root detached
/// from its parent's Taffy child list, and the `ifc_dirty` pass that a `none` →
/// rendered crossing runs re-measures it *against that cache*. Nothing
/// invalidated it, so the box kept the font it was last measured in — and,
/// since the tick no longer re-measures a paused sample, kept it for good.
/// `main` healed it on the next frame by spinning, which is what makes this a
/// regression rather than only an old hole; the hole is #784, and
/// `showing_a_panel_that_also_shrinks_its_text_remeasures_the_inline_block` is
/// its non-animated twin.
///
/// The animation is finite with a `forwards` fill, so the size it is paused at
/// is its end (64px) whatever the scheduler does, and showing the panel re-mints
/// it paused at t=0, i.e. at 32px.
///
/// **The two show routes are two tests on purpose.** They are not the same
/// question: an inline `display` write re-cascades the panel alone, so the span
/// is reached only by `restart_animations_in_subtree`, while a class re-cascades
/// the subtree and the span's own cascade does the work. Deleting the walk's
/// re-measure therefore fails one of them and not the other, and a single test
/// looping over both routes could not say which — it stops at the first.
fn shown_panel_case(inline_route: bool) {
    let small = atomic_inline_reference(32.0);
    let big = atomic_inline_reference(64.0);
    assert_ne!(
        small, big,
        "precondition: the two fonts measure differently"
    );

    let (mut doc, panel, ib, span) = atomic_inline_panel("tb grows", "panel--here");
    doc.advance_animation_clock_ms(120.0);
    frame(&mut doc);
    doc.set_attribute(span, "class", "tb grows p");
    doc.resolve_layout(VP.0, VP.1);
    assert_eq!(
        font_size(&doc, span),
        64.0,
        "precondition: paused at its fill"
    );
    assert_eq!(ib_size(&doc, ib), big, "precondition: measured at 64px");

    if inline_route {
        doc.set_style(panel, "display", "none");
    } else {
        doc.set_attribute(panel, "class", "panel--gone");
    }
    doc.resolve_layout(VP.0, VP.1);
    if inline_route {
        doc.set_style(panel, "display", "block");
    } else {
        doc.set_attribute(panel, "class", "panel--here");
    }
    doc.resolve_layout(VP.0, VP.1);

    assert_eq!(
        font_size(&doc, span),
        32.0,
        "precondition: shown again, the animation is re-minted paused at t=0"
    );
    assert_eq!(
        ib_size(&doc, ib),
        small,
        "the inline-block is measured in the font its span shows"
    );
    quiet_frame(&mut doc, 0);
    assert_eq!(ib_size(&doc, ib), small, "and stays");
}

/// The **inline** `display` route: only the panel is re-cascaded, so the span is
/// reached by `restart_animations_in_subtree` alone.
#[test]
fn a_paused_font_size_animation_in_a_panel_shown_inline_resizes_its_inline_block() {
    shown_panel_case(true);
}

/// The **class** route: the subtree is re-cascaded, so the span's own cascade
/// asks for the re-measure.
#[test]
fn a_paused_font_size_animation_in_a_panel_shown_by_class_resizes_its_inline_block() {
    shown_panel_case(false);
}

/// The same freeze with no animation anywhere: the panel crosses `none` → block
/// **and** a descendant selector shrinks the span's font in one pass.
///
/// This is **#784**'s own repro, with no animation anywhere: the hole is the
/// structural pass measuring an atomic inline against a Taffy cache nothing
/// invalidated, and an animation is only one way to reach it. Pre-existing, and
/// here because the animated case's fix is the same fix — and because it is the
/// half that says so.
#[test]
fn showing_a_panel_that_also_shrinks_its_text_remeasures_the_inline_block() {
    let small = atomic_inline_reference(32.0);
    let big = atomic_inline_reference(64.0);

    let (mut doc, panel, ib, _span) = atomic_inline_panel("tb", "panel--here big");
    assert_eq!(ib_size(&doc, ib), big, "precondition: 64px, shown");

    doc.set_attribute(panel, "class", "panel--gone big");
    doc.resolve_layout(VP.0, VP.1);

    // One pass: shown again, and shrunk to 32px.
    doc.set_attribute(panel, "class", "panel--here small");
    doc.resolve_layout(VP.0, VP.1);
    assert_eq!(
        ib_size(&doc, ib),
        small,
        "the box is measured in the font the pass that showed it gave the span"
    );
}
