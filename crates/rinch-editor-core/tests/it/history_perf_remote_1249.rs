//! A timing run of the history under a peer's keystrokes (#1249, from the
//! review of PR #1889), ignored by default: `cargo test -p rinch-editor-core
//! --test it z_perf_remote_keystrokes -- --ignored --nocapture`, with
//! `R1889_MAX` keystrokes (16000). Split out of `history_props_1249.rs`.
use crate::history_props_1249::{schema, st_html};
use rinch_editor_core::{EditorState, Fragment, Node, Pos, Selection, Slice, Transaction};

fn rss_kb() -> usize {
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| {
            s.split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<usize>().ok())
        })
        .unwrap_or(0)
        * 4
}

/// One local edit, then N peer keystrokes (each a whole-paragraph replace in a
/// paragraph other than mine, as the collab integration applies them).
#[test]
#[ignore]
fn z_perf_remote_keystrokes() {
    let max: usize = std::env::var("R1889_MAX")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(16000);
    let paras: String = (0..50)
        .map(|i| format!("<p>paragraph number {i}</p>"))
        .collect();
    let mut st = st_html(&paras);
    st = local(&st, 1, |tr| {
        tr.set_selection(Selection::cursor(Pos(3)));
        tr.insert_text("X").unwrap();
    });
    let schema = schema();
    let base = rss_kb();
    let mut n = 0usize;
    let mut next_report = 1000usize;
    let t0 = std::time::Instant::now();
    let mut last = t0;
    while n < max {
        // peer types one char at the end of paragraph 25
        let idx = 25;
        let start: usize = (0..idx).map(|i| st.doc.child(i).node_size()).sum();
        let old = st.doc.child(idx).clone();
        let text = format!("{}{}", chars_of(&old), (b'A' + (n % 26) as u8) as char);
        let newp = schema
            .branch(
                "paragraph",
                Fragment::from_node(schema.text(&text).unwrap()),
            )
            .unwrap();
        let mut tr = st.tr();
        tr.replace(
            start,
            start + old.node_size(),
            Slice::new(Fragment::from_node(newp), 0, 0),
        )
        .unwrap();
        tr.set_add_to_history(false);
        st = st.apply(tr);
        // keep the paragraph short so doc cost stays constant
        if text.len() > 60 {
            let start: usize = (0..idx).map(|i| st.doc.child(i).node_size()).sum();
            let old = st.doc.child(idx).clone();
            let newp = schema
                .branch("paragraph", Fragment::from_node(schema.text("p").unwrap()))
                .unwrap();
            let mut tr = st.tr();
            tr.replace(
                start,
                start + old.node_size(),
                Slice::new(Fragment::from_node(newp), 0, 0),
            )
            .unwrap();
            tr.set_add_to_history(false);
            st = st.apply(tr);
            n += 1;
        }
        n += 1;
        if n >= next_report {
            let now = std::time::Instant::now();
            let per = (now - last).as_secs_f64() * 1e6 / (next_report as f64 / 2.0).max(1.0);
            eprintln!(
                "PERF n={n} last-batch us/tx={per:.1} rss_delta_kb={}",
                rss_kb().saturating_sub(base)
            );
            last = now;
            next_report *= 2;
        }
    }
    let u0 = std::time::Instant::now();
    let undone = st.run("undo").unwrap();
    eprintln!(
        "PERF undo after {n}: {:.1} ms, X gone {}",
        u0.elapsed().as_secs_f64() * 1e3,
        !chars_of(undone.doc.child(0)).contains('X')
    );
    // a local keystroke now
    let k0 = std::time::Instant::now();
    let _ = local(&st, 100_000, |tr| {
        tr.set_selection(Selection::cursor(Pos(4)));
        tr.insert_text("Y").unwrap();
    });
    eprintln!(
        "PERF local keystroke after {n}: {:.1} us",
        k0.elapsed().as_secs_f64() * 1e6
    );
}

fn chars_of(n: &Node) -> String {
    if let Some(t) = n.text() {
        return t.to_string();
    }
    (0..n.child_count()).map(|i| chars_of(n.child(i))).collect()
}

fn local(st: &EditorState, time: u64, build: impl FnOnce(&mut Transaction)) -> EditorState {
    let mut tr = st.tr();
    tr.set_time(time);
    build(&mut tr);
    st.apply(tr)
}
