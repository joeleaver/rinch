//! Containing blocks that come and go with a transition or an animation, which
//! no cascade sees.

use super::*;

#[test]
fn b1_transform_transition_finishing_at_none_position_only_box() {
    let tr = "transition: transform 1000ms linear;";
    let mut doc = build(&page(
        &format!("{tr}transform: translateX(20px);"),
        "",
        BOXES,
    ));
    let cb = m(&doc, "cb");
    doc.set_attribute(cb, "style", &format!("{CBS}{tr}transform: none;"));
    frame(&mut doc);
    assert!(
        doc.tree.animations.active_transitions.contains_key(&cb.0),
        "control: transition runs"
    );
    let _ = doc.take_dirty_nodes();
    finish_transitions(&mut doc, cb);
    doc.tick_transitions();
    assert!(
        !doc.tree.nodes[cb.0].establishes_abs_containing_block(),
        "control"
    );
    frame(&mut doc);
    twin(
        &doc,
        &page(&format!("{tr}transform: none;"), "", BOXES),
        "transition finished at none",
    );
}

#[test]
fn b2_transform_transition_starting_from_none() {
    let tr = "transition: transform 1000ms linear;";
    let mut doc = build(&page(tr, "", BOXES));
    let cb = m(&doc, "cb");
    doc.set_attribute(
        cb,
        "style",
        &format!("{CBS}{tr}transform: translateX(20px);"),
    );
    frame(&mut doc);
    assert!(
        doc.tree.animations.active_transitions.contains_key(&cb.0),
        "control: transition runs"
    );
    let _ = doc.take_dirty_nodes();
    finish_transitions(&mut doc, cb);
    doc.tick_transitions();
    frame(&mut doc);
    // compare relative to cb: the fresh twin has the final transform
    twin(
        &doc,
        &page(&format!("{tr}transform: translateX(20px);"), "", BOXES),
        "transition from none finished",
    );
}

fn anim_page(class: &str) -> String {
    format!(
        r#"<style>@keyframes k {{ from {{ transform: translateX(30px); }} to {{ transform: translateX(10px); }} }} .run {{ animation: k 1000ms linear; }}</style>{}"#,
        page("", "", BOXES).replacen(
            r#"data-m="cb""#,
            &format!(r#"data-m="cb" class="{class}""#),
            1
        )
    )
}

#[test]
fn b3_animation_start_after_first_layout() {
    let mut doc = build(&anim_page(""));
    let cb = m(&doc, "cb");
    doc.set_attribute(cb, "class", "run");
    frame(&mut doc);
    assert!(
        doc.tree.animations.active_animations.contains_key(&cb.0),
        "control: animation runs"
    );
    assert!(
        doc.tree.nodes[cb.0].establishes_abs_containing_block(),
        "control: cb while animating"
    );
    // the twin: a document that has the class from the start
    let fresh = build(&anim_page("run"));
    let rel = |d: &RinchDocument, n: &str| {
        let r = rects(d);
        let (c, x) = (r["cb"], r[n]);
        [x[0] - c[0], x[1] - c[1], x[2], x[3]]
    };
    for n in ["a", "b", "bc", "s"] {
        assert_eq!(
            rel(&doc, n),
            rel(&fresh, n),
            "{n} once the animation started"
        );
    }
}

/// #783 (found by this review, failed on main ee5123ba): a finished animation
/// with no fill used to be dropped by `animation::tick_animations` with nothing
/// restoring the base style, so the last sample stayed in `computed_style` —
/// here the cb kept a transform, and stayed a containing block — until
/// something re-cascaded the node. The finishing tick now restyles the node.
#[test]
fn b4_animation_ending_without_fill() {
    let mut doc = build(&anim_page("run"));
    let cb = m(&doc, "cb");
    assert!(
        doc.tree.nodes[cb.0].establishes_abs_containing_block(),
        "control"
    );
    let _ = doc.take_dirty_nodes();
    for a in doc
        .tree
        .animations
        .active_animations
        .get_mut(&cb.0)
        .unwrap()
    {
        a.start_time_ms -= 100_000.0;
    }
    doc.tick_animations();
    // The finishing tick asks for a restyle of the node (#783); the cascaded
    // `transform: none` is back once the frame that shows the end resolves.
    frame(&mut doc);
    assert!(
        !doc.tree.nodes[cb.0].establishes_abs_containing_block(),
        "control: finished, no fill"
    );
    twin(
        &doc,
        &page("", "", BOXES),
        "animation finished without fill",
    );
}

// ---- position-only twins (no size-dependent box to drag a layout in) ----

const POS: &str = r#"<div data-m="a" style="position: absolute; right: 5px; bottom: 7px; width: 40px; height: 20px"></div><div data-m="s" style="position: absolute; width: 10px; height: 10px"></div>"#;

#[test]
fn p1_transition_finishing_at_none_position_only() {
    let tr = "transition: transform 1000ms linear;";
    let mut doc = build(&page(&format!("{tr}transform: translateX(20px);"), "", POS));
    let cb = m(&doc, "cb");
    doc.set_attribute(cb, "style", &format!("{CBS}{tr}transform: none;"));
    frame(&mut doc);
    assert!(
        doc.tree.animations.active_transitions.contains_key(&cb.0),
        "control: transition runs"
    );
    let _ = doc.take_dirty_nodes();
    finish_transitions(&mut doc, cb);
    doc.tick_transitions();
    assert!(
        !doc.tree.nodes[cb.0].establishes_abs_containing_block(),
        "control"
    );
    frame(&mut doc);
    twin(
        &doc,
        &page(&format!("{tr}transform: none;"), "", POS),
        "transition finished at none (position only)",
    );
}

#[test]
fn p2_transition_starting_from_none_position_only() {
    let tr = "transition: transform 1000ms linear;";
    let mut doc = build(&page(tr, "", POS));
    let cb = m(&doc, "cb");
    doc.set_attribute(
        cb,
        "style",
        &format!("{CBS}{tr}transform: translateX(20px);"),
    );
    frame(&mut doc);
    assert!(
        doc.tree.animations.active_transitions.contains_key(&cb.0),
        "control: transition runs"
    );
    // first frame of the run: the cb contains the boxes already
    let rel = |d: &RinchDocument, n: &str| {
        let r = rects(d);
        let (c, x) = (r["cb"], r[n]);
        [x[0] - c[0], x[1] - c[1]]
    };
    assert_eq!(
        rel(&doc, "a"),
        [355.0, 273.0],
        "mid-run: resolved against the cb"
    );
}

#[test]
fn p3_position_only_membership() {
    for (name, on) in [
        ("position", "position: relative;"),
        ("transform", "transform: translateX(0);"),
    ] {
        let mut doc = build(&page("", "", POS));
        let cb = m(&doc, "cb");
        let (p, v) = on.trim_end_matches(';').split_once(": ").unwrap();
        doc.set_style(cb, p, v);
        frame(&mut doc);
        twin(&doc, &page(on, "", POS), &format!("gain {name}"));
        doc.set_attribute(cb, "style", CBS);
        frame(&mut doc);
        twin(&doc, &page("", "", POS), &format!("lose {name}"));
    }
    let on = "position: relative;";
    for (name, mid) in [
        ("contents", "display: contents;"),
        ("inline", "display: inline;"),
        ("inline-block", "display: inline-block;"),
        ("relative", "position: relative;"),
        ("none", "display: none;"),
    ] {
        let mut doc = build(&page(on, "", POS));
        let mid_id = m(&doc, "mid");
        doc.set_attribute(mid_id, "style", &format!("{MID}{mid}"));
        frame(&mut doc);
        twin(&doc, &page(on, mid, POS), &format!("mid -> {name}"));
        doc.set_attribute(mid_id, "style", MID);
        frame(&mut doc);
        twin(&doc, &page(on, "", POS), &format!("mid back from {name}"));
    }
    // an extra wrapper between mid and the boxes toggles contents
    let wrap = |w: &str| {
        page(
            on,
            "",
            &format!(
                r#"<div data-m="w" style="margin: 4px 0 0 6px; width: 50px; height: 50px; {w}">{POS}</div>"#
            ),
        )
    };
    let mut doc = build(&wrap("display: contents;"));
    let w = m(&doc, "w");
    doc.set_style(w, "display", "block");
    frame(&mut doc);
    twin(&doc, &wrap("display: block;"), "wrapper left contents");
    doc.set_style(w, "display", "contents");
    frame(&mut doc);
    twin(
        &doc,
        &wrap("display: contents;"),
        "wrapper back to contents",
    );
}

/// Animation with a transform starts on the cb after the first layout:
/// position-only boxes.
#[test]
fn p4_animation_start_position_only() {
    let pg = |class: &str| {
        format!(
            r#"<style>@keyframes k {{ from {{ transform: translateX(30px); }} to {{ transform: translateX(10px); }} }} .run {{ animation: k 1000ms linear; }}</style>{}"#,
            page("", "", POS).replacen(
                r#"data-m="cb""#,
                &format!(r#"data-m="cb" class="{class}""#),
                1
            )
        )
    };
    let mut doc = build(&pg(""));
    let cb = m(&doc, "cb");
    doc.set_attribute(cb, "class", "run");
    frame(&mut doc);
    assert!(
        doc.tree.nodes[cb.0].establishes_abs_containing_block(),
        "control: cb while animating"
    );
    let rel = |d: &RinchDocument, n: &str| {
        let r = rects(d);
        let (c, x) = (r["cb"], r[n]);
        [x[0] - c[0], x[1] - c[1]]
    };
    assert_eq!(
        rel(&doc, "a"),
        [355.0, 273.0],
        "resolved against the animated cb"
    );
}
