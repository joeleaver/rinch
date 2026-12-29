//! #3857, #3869 — whose a table's height is, and that a relayout keeps it.
//! A length or percentage `height`, `min-height` or `max-height` is the
//! table box's, its captions outside; a `stretch` one is the wrapper's, also
//! where its containing block is not its parent; and a column flex container
//! holds the wrapper by every min and max. A table resolves them itself, from
//! its parent's height, so its parent changing height must measure it again.
//!
//! `table_height_provenance_chrome_3869/chrome_159.txt` holds 369 layouts
//! measured in Chrome 159 with `getBoundingClientRect`: a sample of 17,288
//! compared once, then the layouts an earlier fix of these got wrong (a box
//! beside a table on its baseline, content minimums in a `1fr` row, a row's
//! empty table with a `min-height`). A line is a case (its name, markup and what Chrome gives),
//! or, from `+`, a restyle of the case above it (its name, the `data-m` of the
//! box restyled, that box's new `style`, what Chrome gives then). What Chrome
//! gives is each `data-m` box's top, from the case's, and height. Markup
//! repeated in nearly every case is a `{name}` ([`markup`]). Nothing depends
//! on the host's fonts.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::testing::query_selector;

const CHROME: &str = include_str!("table_height_provenance_chrome_3869/chrome_159.txt");

/// A case's markup, its `{name}`s written out.
fn markup(short: &str) -> String {
    short
        .replace(
            "{case}",
            "<div data-m='case' data-case style='position:relative;",
        )
        .replace("{table}", "<table data-m='t' style='")
        .replace(
            "{two}",
            "<caption data-m='c0' style='height:20px;padding:0'></caption>\
             <caption data-m='c1' style='caption-side:bottom;height:15px;padding:0'></caption>",
        )
        .replace(
            "{row}",
            "<tr><td data-m='cell' style='padding:0;height:30px;width:40px'></td></tr></table>",
        )
        .replace("{0}", "line-height:0;font-size:0'>")
}

/// Every `data-m` box, by name: its top from the case's, and its height.
type Boxes = Vec<(String, f32, f32)>;

fn boxes(doc: &RinchDocument) -> Boxes {
    let top = |id| rinch_dom::paint::compute_absolute_position(&doc.tree, id, 1.0).1;
    let case = top(query_selector(&doc.tree, "[data-case]")[0]);
    let mut all: Boxes = query_selector(&doc.tree, "[data-m]")
        .into_iter()
        .map(|id| {
            (
                doc.get_attribute(NodeId(id), "data-m").unwrap(),
                (top(id) - case) as f32,
                doc.tree.get(id).unwrap().layout.height,
            )
        })
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

/// Chrome's answer, `name=top,height` for each box.
fn chrome(answer: &str) -> Boxes {
    let mut all: Boxes = answer
        .split(' ')
        .map(|b| {
            let (name, numbers) = b.split_once('=').unwrap();
            let (top, height) = numbers.split_once(',').unwrap();
            (
                name.to_string(),
                top.parse().unwrap(),
                height.parse().unwrap(),
            )
        })
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

/// The same boxes, each within the half pixel layout rounds away.
fn near(a: &Boxes, b: &Boxes) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.0 == b.0 && (a.1 - b.1).abs() <= 0.5 && (a.2 - b.2).abs() <= 0.5)
}

fn restyle(doc: &mut RinchDocument, name: &str, style: &str) {
    let id = query_selector(&doc.tree, &format!("[data-m={name}]"))[0];
    doc.set_attribute(NodeId(id), "style", style);
}

/// `html` laid out once, with box `name` given `style` first, if any.
fn lay_out(html: &str, first: Option<(&str, &str)>) -> RinchDocument {
    let mut doc = RinchDocument::new();
    doc.load_css("body { margin: 0 }");
    let body = doc.body();
    doc.set_inner_html(body, html);
    if let Some((name, style)) = first {
        restyle(&mut doc, name, style);
    }
    doc.resolve_layout(800.0, 600.0);
    doc
}

#[test]
fn a_tables_height_is_chromes_and_a_relayout_is_a_fresh_layout_issue_3869() {
    let (mut cases, mut restyles, mut wrong) = (0, 0, Vec::new());
    let mut case = ("", String::new());
    for line in CHROME.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        if let [name, short, answer] = fields[..] {
            cases += 1;
            case = (name, markup(short));
            let got = boxes(&lay_out(&case.1, None));
            if !near(&got, &chrome(answer)) {
                wrong.push(format!("{name}: {got:?}, Chrome {answer}"));
            }
            continue;
        }
        let [change, name, style, answer] = fields[..] else {
            panic!("not a case: {line}");
        };
        restyles += 1;
        let mut doc = lay_out(&case.1, None);
        restyle(&mut doc, name, style);
        doc.resolve_layout(800.0, 600.0);
        let got = boxes(&doc);
        let fresh = boxes(&lay_out(&case.1, Some((name, style))));
        if got != fresh {
            wrong.push(format!(
                "{} {change}: relaid out {got:?}, fresh {fresh:?}",
                case.0
            ));
        }
        if !near(&got, &chrome(answer)) {
            wrong.push(format!("{} {change}: {got:?}, Chrome {answer}", case.0));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    assert_eq!((cases, restyles), (275, 94));
}
