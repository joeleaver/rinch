//! Cost probes, printed (run with `--nocapture`).

use super::*;

fn rows_page(n: usize, card: &str, badge_parent: &str) -> String {
    let mut s = format!(r#"<div data-m="card" style="width: 500px; {card}">"#);
    for i in 0..n {
        s += &format!(
            r#"<div style="{badge_parent} height: 20px"><div style="position: absolute; right: 2px; top: 2px; width: 8px; height: 8px"></div><span>row {i}</span></div>"#
        );
    }
    s + "</div>"
}

#[test]
fn q1_flip_cost_with_unaffected_absolutes() {
    for n in [20usize, 500] {
        let mut doc = build(&rows_page(n, "", "position: relative;"));
        let card = m(&doc, "card");
        let _ = doc.take_dirty_nodes();
        let mut out = vec![];
        for v in ["translateY(-2px)", "none", "translateY(-2px)", "none"] {
            let before = doc.tree.taffy_computes;
            let t = std::time::Instant::now();
            doc.set_style(card, "transform", v);
            frame(&mut doc);
            out.push((doc.tree.taffy_computes - before, t.elapsed().as_micros()));
            let _ = doc.take_dirty_nodes();
        }
        eprintln!("Q1 n={n}: (computes, us) per hover flip = {out:?}");
        assert!(
            out.iter().all(|o| o.0 == 0),
            "a flip that reaches no absolute box ran Taffy: {out:?}"
        );
        // colour-only control
        let before = doc.tree.taffy_computes;
        let t = std::time::Instant::now();
        doc.set_style(card, "background-color", "red");
        frame(&mut doc);
        eprintln!(
            "Q1 n={n}: colour control computes={} us={}",
            doc.tree.taffy_computes - before,
            t.elapsed().as_micros()
        );
    }
}

#[test]
fn q2_transition_ticks_run_no_compute() {
    let tr = "transition: transform 1000ms linear;";
    let mut doc = build(&page(tr, "", BOXES));
    let cb = m(&doc, "cb");
    let c0 = doc.tree.taffy_computes;
    doc.set_attribute(
        cb,
        "style",
        &format!("{CBS}{tr}transform: translateX(20px);"),
    );
    frame(&mut doc);
    let start = doc.tree.taffy_computes - c0;
    let mut ticks = vec![];
    for _ in 0..3 {
        let c = doc.tree.taffy_computes;
        doc.advance_animation_clock_ms(20.0);
        doc.tick_transitions();
        frame(&mut doc);
        ticks.push(doc.tree.taffy_computes - c);
        let _ = doc.take_dirty_nodes();
    }
    let c = doc.tree.taffy_computes;
    finish_transitions(&mut doc, cb);
    doc.tick_transitions();
    frame(&mut doc);
    eprintln!(
        "Q2 start={start} ticks={ticks:?} finish={}",
        doc.tree.taffy_computes - c
    );
    assert_eq!(ticks, vec![0, 0, 0], "a mid-run tick ran Taffy");
}

#[test]
fn q3_inset_drag_computes() {
    for (name, cbs, mids, style) in [
        (
            "direct child",
            "",
            "position: relative;",
            "left: 5px; top: 5px; width: 40px; height: 20px",
        ),
        (
            "ancestor, position only",
            "position: relative;",
            "",
            "left: 5px; top: 5px; width: 40px; height: 20px",
        ),
        (
            "ancestor, paired insets",
            "position: relative;",
            "",
            "left: 5px; right: 5px; top: 5px; height: 20px",
        ),
        (
            "ancestor, pct size",
            "position: relative;",
            "",
            "left: 5px; top: 5px; width: 50%; height: 20px",
        ),
        (
            "icb",
            "",
            "",
            "left: 5px; top: 5px; width: 40px; height: 20px",
        ),
    ] {
        let mut doc = build(&page(
            cbs,
            mids,
            &format!(
                r#"<div data-m="a" style="position: absolute; {style}"><div data-m="k" style="width: 50%; height: 50%"></div></div>"#
            ),
        ));
        let a = m(&doc, "a");
        let mut per = vec![];
        for i in 0..4 {
            let c = doc.tree.taffy_computes;
            let l = format!("{}px", 10 + i * 7);
            doc.set_styles(a, &[("left", &l), ("top", &l)]);
            frame(&mut doc);
            per.push(doc.tree.taffy_computes - c);
        }
        eprintln!("Q3 {name}: computes per drag move = {per:?}");
        let final_style = style
            .replace("left: 5px", "left: 31px")
            .replace("top: 5px", "top: 31px");
        twin(
            &doc,
            &page(
                cbs,
                mids,
                &format!(
                    r#"<div data-m="a" style="position: absolute; {final_style}"><div data-m="k" style="width: 50%; height: 50%"></div></div>"#
                ),
            ),
            name,
        );
        assert!(per.iter().all(|&c| c == 1), "{name}: {per:?}");
    }
}
