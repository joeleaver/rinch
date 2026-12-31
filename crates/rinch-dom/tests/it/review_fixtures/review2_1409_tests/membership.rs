//! Which boxes a containing block holds, as styles and the tree change.

use super::*;

#[test]
fn a1_ancestor_gains_and_loses_position_transform_contents() {
    for (name, on) in [
        ("position", "position: relative;"),
        ("transform", "transform: translateX(0);"),
        ("transform-nz", "transform: translate(4px, 6px);"),
    ] {
        let mut doc = build(&page("", "", BOXES));
        let cb = m(&doc, "cb");
        doc.set_attribute(cb, "style", &format!("{CBS}{on}"));
        frame(&mut doc);
        twin(&doc, &page(on, "", BOXES), &format!("gain {name}"));
        doc.set_attribute(cb, "style", CBS);
        frame(&mut doc);
        twin(&doc, &page("", "", BOXES), &format!("lose {name}"));
        // through set_style
        let (p, v) = on.trim_end_matches(';').split_once(": ").unwrap();
        doc.set_style(cb, p, v);
        frame(&mut doc);
        twin(
            &doc,
            &page(on, "", BOXES),
            &format!("set_style gain {name}"),
        );
    }
    // the cb becomes display: contents (stops establishing) and back
    let on = "position: relative;";
    let mut doc = build(&page(on, "", BOXES));
    let cb = m(&doc, "cb");
    doc.set_attribute(cb, "style", &format!("{CBS}{on}display: contents;"));
    frame(&mut doc);
    twin(
        &doc,
        &page(&format!("{on}display: contents;"), "", BOXES),
        "cb contents",
    );
    doc.set_attribute(cb, "style", &format!("{CBS}{on}"));
    frame(&mut doc);
    twin(&doc, &page(on, "", BOXES), "cb back from contents");
}

#[test]
fn a2_mid_toggles_contents_inline_position_none() {
    let on = "position: relative;";
    for (name, mid) in [
        ("contents", "display: contents;"),
        ("inline", "display: inline;"),
        ("inline-block", "display: inline-block;"),
        ("relative", "position: relative;"),
        ("transform", "transform: scale(1);"),
        ("none", "display: none;"),
        ("flex", "display: flex;"),
    ] {
        let mut doc = build(&page(on, "", BOXES));
        let mid_id = m(&doc, "mid");
        doc.set_attribute(mid_id, "style", &format!("{MID}{mid}"));
        frame(&mut doc);
        twin(&doc, &page(on, mid, BOXES), &format!("mid -> {name}"));
        doc.set_attribute(mid_id, "style", MID);
        frame(&mut doc);
        twin(&doc, &page(on, "", BOXES), &format!("mid back from {name}"));
        // and starting from the toggled state
        let mut doc = build(&page(on, mid, BOXES));
        let mid_id = m(&doc, "mid");
        doc.set_attribute(mid_id, "style", MID);
        frame(&mut doc);
        twin(&doc, &page(on, "", BOXES), &format!("from {name}"));
    }
}

#[test]
fn a3_moves_removes_reinserts() {
    let on = "position: relative;";
    let empty = "";
    // move a to mid2 (other containing block)
    let mut doc = build(&page(on, "", BOXES));
    for name in ["a", "b", "s"] {
        let (x, mid2) = (m(&doc, name), m(&doc, "mid2"));
        doc.append_child(mid2, x);
    }
    frame(&mut doc);
    let moved = format!(
        r#"<div data-m="cb" style="{CBS}{on}"><div style="height: 20px"></div><div data-m="mid" style="{MID}">{empty}</div></div><div data-m="cb2" style="{CBS}position: relative"><div data-m="mid2" style="{MID}">{BOXES}</div></div>"#
    );
    twin(&doc, &moved, "moved to another containing block");
    // move to be direct children of cb2 (Taffy's own answer)
    for name in ["a", "b", "s"] {
        let (x, cb2) = (m(&doc, name), m(&doc, "cb2"));
        doc.append_child(cb2, x);
    }
    frame(&mut doc);
    let direct = format!(
        r#"<div data-m="cb" style="{CBS}{on}"><div style="height: 20px"></div><div data-m="mid" style="{MID}"></div></div><div data-m="cb2" style="{CBS}position: relative"><div data-m="mid2" style="{MID}"></div>{BOXES}</div>"#
    );
    twin(&doc, &direct, "moved to direct children");
    // back under mid (first cb), with remove + frame + reinsert
    for name in ["a", "b", "s"] {
        let x = m(&doc, name);
        doc.remove_node(x);
        frame(&mut doc);
        let mid = m(&doc, "mid");
        doc.append_child(mid, x);
        frame(&mut doc);
    }
    twin(&doc, &page(on, "", BOXES), "removed, framed, re-inserted");
    // remove and reinsert in one frame, reversed order (keyed reorder shape)
    let mid = m(&doc, "mid");
    let (a, s) = (m(&doc, "a"), m(&doc, "s"));
    doc.insert_before(mid, s, a);
    frame(&mut doc);
    let reordered = BOXES.to_string();
    let d = diff(&doc, &page(on, "", &reordered));
    assert!(d.is_empty(), "reorder: {d:?}");
}

#[test]
fn a4_inner_html_and_slab_reuse() {
    let on = "position: relative;";
    let mut doc = build(&page(on, "", BOXES));
    let mid = m(&doc, "mid");
    // replace with plain boxes (ids recycled to non-absolute nodes), frame
    let plain = r#"<div data-m="p1" style="width: 20px; height: 20px"></div><div data-m="p2" style="width: 50%; height: 20px"><div data-m="p3" style="width: 50%; height: 5px"></div></div><div data-m="p4" style="height: 9px"></div>"#;
    doc.set_inner_html(mid, plain);
    frame(&mut doc);
    twin(&doc, &page(on, "", plain), "recycled as plain");
    assert!(
        doc.tree.out_of_flow.ancestor_absolutes.is_empty(),
        "set not drained: {:?}",
        doc.tree.out_of_flow.ancestor_absolutes
    );
    // recycle straight into direct-parent absolutes with no frame between
    doc.set_inner_html(mid, BOXES);
    let direct = r#"<div data-m="w" style="position: relative; width: 100px; height: 50px; margin-left: 9px"><div data-m="d1" style="position: absolute; inset: 2px"></div><div data-m="d2" style="position: absolute; right: 1px; width: 50%; height: 4px"></div></div>"#;
    doc.set_inner_html(mid, direct);
    frame(&mut doc);
    twin(&doc, &page(on, "", direct), "recycled as direct absolutes");
    // and with a scroll between (stale placed_absolutes ids)
    doc.set_inner_html(mid, BOXES);
    frame(&mut doc);
    doc.set_inner_html(mid, direct);
    doc.set_scroll_top(mid, 5.0);
    doc.set_scroll_top(m(&doc, "cb"), 3.0);
    doc.set_scroll_top(mid, 0.0);
    doc.set_scroll_top(m(&doc, "cb"), 0.0);
    frame(&mut doc);
    twin(
        &doc,
        &page(on, "", direct),
        "recycled with a scroll before the frame",
    );
}

#[test]
fn a5_display_none_roundtrips() {
    let on = "position: relative;";
    for target in ["cb", "mid", "a", "b"] {
        let mut doc = build(&page(on, "", BOXES));
        let t = m(&doc, target);
        doc.set_style(t, "display", "none");
        frame(&mut doc);
        // change the cb while hidden
        let cb = m(&doc, "cb");
        doc.set_style(cb, "width", "350px");
        frame(&mut doc);
        doc.set_style(t, "display", "block");
        frame(&mut doc);
        let mut fresh = build(&page(on, "", BOXES));
        let t2 = m(&fresh, target);
        let cb2 = m(&fresh, "cb");
        fresh.set_style(t2, "display", "block");
        fresh.set_style(cb2, "width", "350px");
        fresh.resolve_layout(VP.0, VP.1 + 40.0);
        let (g, w) = (rects(&doc), rects(&fresh));
        // y positions unaffected by viewport height here (no bottom-anchored ICB)
        assert_eq!(g, w, "hidden {target}, resized, shown");
    }
}
