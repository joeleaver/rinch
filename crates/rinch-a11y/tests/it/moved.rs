//! The hidden-and-bounds walk visits only the subtrees the damage path marked
//! (#3672), and the tree it keeps still equals one built from nothing
//! (`Harness::sync` checks every turn).

use rinch_core::dom::{DomContent, DomScroll};
use rinch_dom::perf::Counter;

use crate::support::Harness;

/// Twenty paragraphs, then a 100px scroller of thirty 20px rows: no white
/// space between tags, so every emitted node is counted below. 105 nodes,
/// 55 of them elements and the document (the walk visits no text).
fn list_page() -> String {
    let mut html = String::from(r#"<div id="outside">"#);
    for i in 0..20 {
        html.push_str(&format!(r#"<p id="p{i}">para {i}</p>"#));
    }
    html.push_str(r#"</div><div id="list" style="overflow:auto; height:100px">"#);
    for i in 0..30 {
        html.push_str(&format!(
            r#"<div id="r{i}" class="row" style="height:20px">row {i}</div>"#
        ));
    }
    html.push_str("</div>");
    html
}

/// Whether the first child of `sel`, its text, is hidden: what
/// `visibility: hidden` on it or an ancestor does.
fn own_text_hidden(h: &Harness, sel: &str) -> bool {
    h.node(sel).children().next().expect("its text").is_hidden()
}

/// How many nodes the walk visited in one turn, and how many nodes it sent.
fn turn(h: &mut Harness) -> (u64, Option<usize>) {
    let before = h.doc.tree.perf.get(Counter::A11yBoundsVisits);
    let sent = h.sync();
    (
        h.doc.tree.perf.get(Counter::A11yBoundsVisits) - before,
        sent,
    )
}

fn top(h: &Harness, sel: &str) -> f64 {
    h.node(sel).data().bounds().expect("bounds").y0
}

#[test]
fn a_turn_with_nothing_marked_walks_nothing() {
    let mut h = Harness::new(&list_page());
    assert_eq!(turn(&mut h), (0, None));
}

#[test]
fn a_scroll_walks_only_the_scrollers_content() {
    let mut h = Harness::new(&list_page());
    let before = top(&h, "#r3");
    let list = h.dom("#list");
    h.doc.set_scroll_top(list, 40.0);
    let (visits, sent) = turn(&mut h);
    // The scroller and its 30 rows. Before #3672 every turn that moved the
    // hit cache walked all 105 nodes.
    assert_eq!(visits, 31);
    // Only the rows moved (text nodes carry no bounds).
    assert_eq!(sent, Some(30));
    assert_eq!(top(&h, "#r3"), before - 40.0);
    // The rows' new place is remembered: restyling the scroller now visits
    // it alone.
    h.set_attr(
        "#list",
        "style",
        "overflow:auto; height:100px; background: red",
    );
    assert_eq!(turn(&mut h).0, 1);
}

#[test]
fn a_restyle_of_one_box_walks_its_subtree() {
    let mut h = Harness::new(&list_page());
    h.set_attr("#p5", "style", "color: red");
    let (visits, _) = turn(&mut h);
    // The paragraph alone (105 before #3672).
    assert_eq!(visits, 1);
}

#[test]
fn a_box_that_grows_moves_what_follows_it() {
    let mut h = Harness::new(&list_page());
    let before = top(&h, "#p10");
    let grown = h.node("#p2").data().bounds().expect("bounds");
    h.set_attr("#p2", "style", "height: 300px");
    let (visits, _) = turn(&mut h);
    assert_eq!(top(&h, "#p10"), before + 300.0 - grown.height());
    // The grown paragraph, the 17 below it and the scroller (laid out
    // again), the 30 rows the scroller moved, and `#outside`, which grew; not
    // the 2 paragraphs above (105 before #3672).
    assert_eq!(visits, 50);
}

#[test]
fn moving_an_ancestor_moves_its_descendants_bounds() {
    let mut h = Harness::new(
        r#"<div id="a"><div id="b"><button id="c">go</button></div></div><p>tail</p>"#,
    );
    let before = top(&h, "#c");
    h.set_attr("#a", "style", "margin-top: 40px");
    turn(&mut h);
    assert_eq!(top(&h, "#c"), before + 40.0);
    // A transform moves the subtree without a layout.
    h.set_attr(
        "#a",
        "style",
        "margin-top: 40px; transform: translateY(15px)",
    );
    turn(&mut h);
    assert_eq!(top(&h, "#c"), before + 55.0);
}

#[test]
fn a_subtree_shown_by_an_attribute_gets_the_bounds_it_moved_to() {
    let mut h = Harness::new(
        r#"<div id="a" aria-hidden="true"><button id="c">go</button></div><p id="p">x</p>"#,
    );
    // Moved while hidden: nothing under a hidden node is compared.
    h.set_attr("#a", "style", "padding-top: 30px");
    turn(&mut h);
    // Shown by an attribute alone, which no selector reads: its write marks
    // the div, and the walk reaches the button.
    let a = h.dom("#a");
    h.doc.remove_attribute(a, "aria-hidden");
    let (visits, _) = turn(&mut h);
    assert_eq!(visits, 2, "the div and the button");
    assert!(!h.node("#a").is_hidden());
    assert_eq!(top(&h, "#c"), top(&h, "#a") + 30.0);
}

#[test]
fn visibility_inherited_from_an_ancestor_flips_the_descendants() {
    let mut h = Harness::new(
        r#"<style>.off { visibility: hidden }</style><div id="a"><span id="s">x</span></div>"#,
    );
    h.set_attr("#a", "class", "off");
    turn(&mut h);
    // `visibility` hides an element's own text, not its subtree (#3671).
    assert!(!h.node("#a").is_hidden());
    assert!(own_text_hidden(&h, "#s"));
    h.set_attr("#a", "class", "");
    turn(&mut h);
    assert!(!own_text_hidden(&h, "#s"));
}

#[test]
fn a_paint_between_turns_loses_nothing() {
    let mut h = Harness::new(&list_page());
    let before = top(&h, "#r3");
    let list = h.dom("#list");
    // The paint drains the damage lists before the tree takes them.
    h.doc.set_scroll_top(list, 20.0);
    h.doc.resolve_layout(crate::support::W, crate::support::H);
    h.doc.tree.consume_paint_dirty();
    let (visits, _) = turn(&mut h);
    assert_eq!(visits, 31);
    assert_eq!(top(&h, "#r3"), before - 20.0);
    // And a paint after the tree took them hands nothing over twice.
    h.doc.tree.consume_paint_dirty();
    assert_eq!(turn(&mut h), (0, None));
    // A change, taken, then painted, then another: only the new one.
    h.set_attr("#p1", "style", "color: red");
    let (visits, _) = turn(&mut h);
    assert_eq!(visits, 1);
    h.doc.tree.consume_paint_dirty();
    h.set_attr("#p2", "style", "color: red");
    let (visits, _) = turn(&mut h);
    assert_eq!(visits, 1);
}

#[test]
fn a_whole_document_restyle_walks_everything() {
    let mut html = String::from(
        "<style>@media (prefers-color-scheme: dark) { #p3 { visibility: hidden } }</style>",
    );
    html.push_str(&list_page());
    let mut h = Harness::new(&html);
    // A scheme change restyles the whole document and marks no node.
    h.doc.set_prefers_dark_color_scheme(true);
    let (visits, _) = turn(&mut h);
    // Every element and the document: 55 (`<style>` is not exposed).
    assert_eq!(visits, 55);
    assert!(own_text_hidden(&h, "#p3"));
    // Painted before the tree took it: the paint hands it over.
    h.doc.set_prefers_dark_color_scheme(false);
    h.doc.resolve_layout(crate::support::W, crate::support::H);
    h.doc.tree.consume_paint_dirty();
    let (visits, _) = turn(&mut h);
    assert_eq!(visits, 55);
    assert!(!own_text_hidden(&h, "#p3"));
}

#[test]
fn a_run_moved_by_its_anonymous_box_resends_its_inlines() {
    // The container keeps its height, so only the block that grew and the
    // anonymous box of the run after it are laid out again.
    let mut h = Harness::new(
        r#"<div id="c" style="height:200px">before<div id="blk" style="height:10px">block</div>after <b id="b">bold</b></div>"#,
    );
    let before = top(&h, "#b");
    h.set_attr("#blk", "style", "height:50px");
    turn(&mut h);
    assert_eq!(top(&h, "#b"), before + 40.0);
}

#[test]
fn inline_content_moved_by_its_lines_resends_its_bounds() {
    let mut h = Harness::new(
        r#"<p id="p" style="width:400px"><b id="t">a</b> <span id="s" role="button">x</span></p>"#,
    );
    let before = h.node("#s").data().bounds().expect("bounds").x0;
    h.set_text("#t", "a much longer run of words");
    turn(&mut h);
    assert!(h.node("#s").data().bounds().expect("bounds").x0 > before);
    // An inline-block moved by its root's padding, which lays out nothing.
    let mut h = Harness::new(r#"<p id="p">x <button id="b">go</button></p>"#);
    let before = top(&h, "#b");
    h.set_attr("#p", "style", "padding-top: 25px");
    turn(&mut h);
    assert_eq!(top(&h, "#b"), before + 25.0);
}

#[test]
fn a_subtree_shown_again_is_walked_whole() {
    let mut h = Harness::new(
        r#"<div id="a" aria-hidden="true"><div id="m"><div id="i"><div id="c" role="button">go</div></div></div></div>"#,
    );
    // Laid out anew while hidden: pushed, but under a hidden node.
    h.set_attr("#i", "style", "padding-top: 30px");
    turn(&mut h);
    let a = h.dom("#a");
    h.doc.remove_attribute(a, "aria-hidden");
    let (visits, _) = turn(&mut h);
    assert_eq!(visits, 4, "the div and everything under it");
    assert_eq!(top(&h, "#c"), top(&h, "#a") + 30.0);
}

#[test]
fn a_root_inside_a_subtree_shown_in_the_same_turn_does_not_cut_it_short() {
    let mut h = Harness::new(
        r#"<div id="a" aria-hidden="true"><div id="x"><div id="y"><div id="z" role="button">go</div></div></div></div>"#,
    );
    h.set_attr("#y", "style", "padding-top: 30px");
    turn(&mut h);
    // `#x` is marked after `#a`, so the walk reaches it first, on its own,
    // and then again from `#a`, which showed.
    let a = h.dom("#a");
    h.doc.remove_attribute(a, "aria-hidden");
    // Not inherited, so nothing below `#x` is restyled.
    h.set_attr("#x", "style", "background: red");
    turn(&mut h);
    assert_eq!(top(&h, "#z"), top(&h, "#a") + 30.0);
}

#[test]
fn a_hidden_box_keeps_its_own_bounds_up_to_date() {
    let mut h = Harness::new(
        r#"<style>.off #x { visibility: hidden }</style><div id="a" class="off"><div id="x"><div id="m"><button>go</button></div></div></div>"#,
    );
    let before = h.node("#x").data().bounds().expect("bounds");
    h.set_attr("#m", "style", "padding-top: 30px");
    h.sync();
    let after = h.node("#x").data().bounds().expect("bounds");
    assert_eq!(after.height(), before.height() + 30.0);
}

#[test]
fn paints_with_no_update_between_keep_no_more_than_the_tree() {
    let mut h = Harness::new(&list_page());
    let list = h.dom("#list");
    // Each paint hands the recorder the scroller (and nothing else); past as
    // many entries as the document has nodes, it walks everything instead.
    for i in 0..300 {
        h.doc.set_scroll_top(list, f64::from(i % 50));
        h.doc.resolve_layout(crate::support::W, crate::support::H);
        h.doc.tree.consume_paint_dirty();
    }
    let (visits, _) = turn(&mut h);
    assert_eq!(visits, 55);
}
