//! Text inside an inline formatting context has no Taffy node.
//!
//! Taffy never lays out a text node that an IFC holds: the IFC root shapes it
//! with Parley and Taffy measures the root. Each such node used to keep a
//! detached Taffy leaf anyway (a slot in Taffy's slotmap and its
//! `NodeContext`, which then also held a copy of the text), about half of every
//! text-heavy document's Taffy nodes. Only a text node Taffy itself places —
//! a flex or grid item's own text — has one now (`text_leaf.rs`).
//!
//! These tests pin the counts on the memory probe's text page, and that a
//! text node gains and loses its leaf as its container's display moves it in
//! and out of an IFC, with the same layout as a document built fresh.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

const VP: (f32, f32) = (800.0, 600.0);

/// `examples/mem-probe`'s text page: 3000 paragraphs (every 40th an `h2`),
/// one text node each, in five font styles.
fn text_page(doc: &mut RinchDocument) {
    let body = doc.body();
    for i in 0..3000 {
        let p = doc.create_element(if i % 40 == 0 { "h2" } else { "p" });
        let style = match i % 5 {
            0 => "font-size: 14px;",
            1 => "font-size: 16px; font-weight: bold;",
            2 => "font-size: 13px; font-style: italic; color: #445;",
            3 => "font-size: 18px; font-family: serif;",
            _ => "font-size: 15px; font-family: monospace;",
        };
        doc.set_attribute(p, "style", style);
        let t = doc.create_text(&format!("paragraph {i} of the memory probe's text page"));
        doc.append_child(p, t);
        doc.append_child(body, p);
    }
}

fn has_leaf(doc: &RinchDocument, id: NodeId) -> bool {
    doc.tree.taffy.taffy_of_node(id.0).is_some()
}

/// The text page holds one Taffy node per element (the document's `<html>`,
/// `<body>` and root, and the 3000 paragraphs) and none for its 3000 text
/// nodes: 3003, where it was 6003 with a leaf per text node.
#[test]
fn the_text_page_has_no_taffy_node_per_text_node() {
    let mut doc = RinchDocument::new();
    text_page(&mut doc);
    doc.resolve_layout(VP.0, VP.1);
    assert_eq!(doc.tree.taffy.box_count(), 3003);
    let text_nodes = doc.tree.nodes.iter().filter(|(_, n)| n.is_text()).count();
    assert_eq!(text_nodes, 3000);
    assert!(
        doc.tree
            .nodes
            .iter()
            .filter(|(_, n)| n.is_text())
            .all(|(id, n)| doc.tree.taffy.taffy_of_node(id).is_none() && n.ifc_root.is_some()),
        "every paragraph's text is its IFC's and has no leaf"
    );
}

/// Every element of the editor scene's document (paragraphs, headings, lists,
/// `strong`/`em`) has a Taffy node; none of its text does.
#[test]
fn rich_text_has_no_taffy_node_per_text_node() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let mut html = String::new();
    for i in 0..200 {
        match i % 25 {
            0 => html.push_str("<h2>a heading</h2>"),
            7 => html.push_str("<ul><li><p>one item</p></li><li><p>another</p></li></ul>"),
            13 => html.push_str("<p>some <strong>strong</strong> <em>emphasis</em> text</p>"),
            _ => html.push_str("<p>a plain paragraph of words</p>"),
        }
    }
    doc.set_inner_html(body, &html);
    doc.resolve_layout(VP.0, VP.1);
    let elements = doc
        .tree
        .nodes
        .iter()
        .filter(|(_, n)| n.is_element())
        .count();
    let with_leaf = doc
        .tree
        .nodes
        .iter()
        .filter(|(id, n)| n.is_text() && doc.tree.taffy.taffy_of_node(*id).is_some())
        .count();
    assert_eq!(with_leaf, 0, "no text node keeps a leaf");
    // One Taffy node per element, plus the document root's.
    assert_eq!(doc.tree.taffy.box_count(), elements + 1);
}

/// Every node's box under `<body>`, in DOM order, with what the node is.
fn boxes(doc: &RinchDocument) -> Vec<(String, [f32; 4])> {
    let mut out = Vec::new();
    let mut stack = vec![doc.body().0];
    while let Some(id) = stack.pop() {
        let node = &doc.tree.nodes[id];
        let what = node
            .tag()
            .map(str::to_string)
            .or_else(|| node.text_content().map(|t| format!("#text {t:?}")))
            .unwrap_or_default();
        let l = node.layout;
        out.push((what, [l.x, l.y, l.width, l.height]));
        stack.extend(node.children.iter().rev().copied());
    }
    out
}

fn settle(doc: &mut RinchDocument) {
    doc.resolve_layout(VP.0, VP.1);
    let fatal = doc.tree_check_verdict().fatal;
    assert!(fatal.is_empty(), "tree check: {fatal:#?}");
}

/// `<div style=CONTAINER>one <b>two</b> three</div>` and the text nodes.
fn mixed(doc: &mut RinchDocument, container: &str) -> (NodeId, [NodeId; 3]) {
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(div, "style", container);
    let one = doc.create_text("one ");
    let b = doc.create_element("b");
    let two = doc.create_text("two");
    let three = doc.create_text(" three");
    doc.append_child(div, one);
    doc.append_child(b, two);
    doc.append_child(div, b);
    doc.append_child(div, three);
    doc.append_child(body, div);
    (div, [one, two, three])
}

const FLEX: &str = "display: flex; width: 300px; font-size: 16px;";
const BLOCK: &str = "display: block; width: 300px; font-size: 16px;";

fn fresh(container: &str) -> RinchDocument {
    let mut doc = RinchDocument::new();
    mixed(&mut doc, container);
    settle(&mut doc);
    doc
}

/// A flex container's own text is an anonymous flex item: Taffy lays it out
/// through its leaf. The `<b>`'s text is the `<b>`'s IFC's.
#[test]
fn a_flex_items_text_keeps_its_leaf() {
    let mut doc = RinchDocument::new();
    let (_, [one, two, three]) = mixed(&mut doc, FLEX);
    assert!(!has_leaf(&doc, one), "text is born without a leaf");
    settle(&mut doc);
    assert!(has_leaf(&doc, one) && has_leaf(&doc, three));
    assert!(!has_leaf(&doc, two));
    assert!(doc.tree.nodes[one.0].layout.width > 0.0);
}

/// Flipping the container between `block` and `flex` gives its text a leaf
/// and takes it away again, and every box is where a document built in the
/// end state puts it.
#[test]
fn a_display_flip_gives_and_takes_the_leaf() {
    let mut doc = RinchDocument::new();
    let (div, [one, two, three]) = mixed(&mut doc, BLOCK);
    settle(&mut doc);
    assert!(!has_leaf(&doc, one) && !has_leaf(&doc, three));
    for (style, leafy) in [(FLEX, true), (BLOCK, false), (FLEX, true)] {
        doc.set_attribute(div, "style", style);
        settle(&mut doc);
        assert_eq!(has_leaf(&doc, one), leafy, "{style}");
        assert_eq!(has_leaf(&doc, three), leafy, "{style}");
        assert!(!has_leaf(&doc, two), "{style}");
        assert_eq!(boxes(&doc), boxes(&fresh(style)), "{style}");
    }
}

/// Moving text from a paragraph into a flex container and back.
#[test]
fn a_moved_text_node_follows_its_container() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let p = doc.create_element("p");
    let flex = doc.create_element("div");
    doc.set_attribute(flex, "style", "display: flex;");
    let t = doc.create_text("moving");
    doc.append_child(p, t);
    doc.append_child(body, p);
    doc.append_child(body, flex);
    settle(&mut doc);
    assert!(!has_leaf(&doc, t));
    doc.append_child(flex, t);
    settle(&mut doc);
    assert!(has_leaf(&doc, t));
    assert!(doc.tree.nodes[t.0].layout.width > 0.0);
    doc.append_child(p, t);
    settle(&mut doc);
    assert!(!has_leaf(&doc, t));
    assert!(doc.tree.nodes[p.0].layout.height > 0.0);
}

/// Text a `display: contents` wrapper splices into a flex container is a
/// flex item, and `set_text_content`'s new text node in a flex container
/// gets its leaf on the next layout.
#[test]
fn contents_and_set_text_content_in_a_flex_container() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let flex = doc.create_element("div");
    doc.set_attribute(flex, "style", "display: flex;");
    let wrap = doc.create_element("span");
    doc.set_attribute(wrap, "style", "display: contents;");
    let t = doc.create_text("spliced");
    doc.append_child(wrap, t);
    doc.append_child(flex, wrap);
    doc.append_child(body, flex);
    settle(&mut doc);
    assert!(has_leaf(&doc, t));
    assert!(doc.tree.nodes[t.0].layout.width > 0.0);

    let other = doc.create_element("div");
    doc.set_attribute(other, "style", "display: flex;");
    doc.append_child(body, other);
    doc.set_text_content(other, "replaced");
    settle(&mut doc);
    let text = doc.tree.nodes[other.0].children[0];
    assert!(doc.tree.taffy.taffy_of_node(text).is_some());
    assert!(doc.tree.nodes[text].layout.width > 0.0);
}

/// `<div style="display: contents">` with `children` under `parent`, the
/// wrapper rsx puts around every `if`, `match` and `for`.
fn wrapper(doc: &mut RinchDocument, parent: NodeId) -> NodeId {
    let w = doc.create_element("div");
    doc.set_attribute(w, "style", "display: contents;");
    doc.append_child(parent, w);
    w
}

/// rsx's `p { "a " if on { "b" } " c" }`: the wrapper holds only inline
/// content, so the marking pass claims the text inside it and after it.
/// Neither gets a leaf, on the first layout or on a later structural pass
/// over the paragraph; a leaf made and freed per pass would be the churn
/// the predicate's own scan of the wrapper is there to prevent.
#[test]
fn text_in_and_after_an_inline_contents_wrapper_never_gets_a_leaf() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let p = doc.create_element("p");
    doc.append_child(body, p);
    let a = doc.create_text("a ");
    doc.append_child(p, a);
    let w = wrapper(&mut doc, p);
    let b = doc.create_text("b");
    doc.append_child(w, b);
    let c = doc.create_text(" c");
    doc.append_child(p, c);
    settle(&mut doc);
    let made = |doc: &mut RinchDocument| {
        doc.tree
            .perf
            .end_frame()
            .get(rinch_dom::perf::Counter::TextLeavesMade)
    };
    assert_eq!(made(&mut doc), 0, "no leaf for the paragraph's text");
    for id in [a, b, c] {
        assert!(!has_leaf(&doc, id));
    }

    // A structural change in the paragraph runs the pass over it again.
    let d = doc.create_text(" d");
    doc.append_child(w, d);
    settle(&mut doc);
    assert_eq!(made(&mut doc), 0, "nor on the next structural pass");
    for id in [a, b, c, d] {
        assert!(!has_leaf(&doc, id));
    }
    assert!(doc.tree.nodes[p.0].layout.height > 0.0);
}

/// The leaves made and freed since the last call.
fn churn(doc: &mut RinchDocument) -> (u64, u64) {
    use rinch_dom::perf::Counter::{TextLeavesFreed, TextLeavesMade};
    let s = doc.tree.perf.end_frame();
    (s.get(TextLeavesMade), s.get(TextLeavesFreed))
}

/// A wrapper holding a block (rsx's `Vec<NodeHandle>` of paragraphs, a `for`
/// over block components) stops the marking at it, but its block container
/// wraps every run of inline content around the block in an anonymous block
/// box, and the box is an IFC root: the text inside the wrapper and after it
/// is IFC content, and is never given a leaf (#3176). It was given one that
/// the marking freed again, (made, freed) = (2, 2) on every structural pass
/// over the container. The boxes are a fresh document's either way.
#[test]
fn text_in_and_after_a_contents_wrapper_holding_a_block_never_gets_a_leaf() {
    fn build(doc: &mut RinchDocument) -> (NodeId, [NodeId; 3]) {
        let body = doc.body();
        let div = doc.create_element("div");
        doc.set_attribute(div, "style", BLOCK);
        doc.append_child(body, div);
        let w = wrapper(doc, div);
        let inside = doc.create_text("inside ");
        doc.append_child(w, inside);
        let block = doc.create_element("div");
        doc.append_child(w, block);
        let in_block = doc.create_text("in a block");
        doc.append_child(block, in_block);
        let after = doc.create_text("after");
        doc.append_child(div, after);
        (w, [inside, in_block, after])
    }
    let mut doc = RinchDocument::new();
    let (w, [inside, in_block, after]) = build(&mut doc);
    settle(&mut doc);
    assert_eq!(churn(&mut doc), (0, 0));
    for id in [inside, in_block, after] {
        assert!(!has_leaf(&doc, id));
        assert!(doc.tree.nodes[id.0].ifc_root.is_some());
    }
    let mut again = RinchDocument::new();
    build(&mut again);
    settle(&mut again);
    assert_eq!(boxes(&doc), boxes(&again));

    // A structural change in the wrapper runs the pass over the container
    // again: the `for` appending a row.
    let row = doc.create_element("div");
    let row_text = doc.create_text("a new row");
    doc.append_child(row, row_text);
    doc.append_child(w, row);
    settle(&mut doc);
    assert_eq!(churn(&mut doc), (0, 0), "nor on the next structural pass");
    for id in [inside, in_block, after, row_text] {
        assert!(!has_leaf(&doc, id));
    }
    let mut fresh_doc = RinchDocument::new();
    let (w2, _) = build(&mut fresh_doc);
    let row = fresh_doc.create_element("div");
    let row_text = fresh_doc.create_text("a new row");
    fresh_doc.append_child(row, row_text);
    fresh_doc.append_child(w2, row);
    settle(&mut fresh_doc);
    assert_eq!(boxes(&doc), boxes(&fresh_doc));
}

/// The same run content one level down: text inside a `display: inline`
/// element that a block-holding wrapper splits (block-in-inline, #513), and
/// text after a wrapper nested in another. The split inline's pieces are its
/// container's run units, so the anonymous boxes claim this text too.
#[test]
fn text_beside_a_block_holding_wrapper_in_a_split_inline_never_gets_a_leaf() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(div, "style", BLOCK);
    doc.append_child(body, div);
    let span = doc.create_element("span");
    doc.append_child(div, span);
    let before = doc.create_text("before ");
    doc.append_child(span, before);
    let outer = wrapper(&mut doc, span);
    let inner = wrapper(&mut doc, outer);
    let block = doc.create_element("div");
    doc.append_child(inner, block);
    let in_block = doc.create_text("in a block");
    doc.append_child(block, in_block);
    let after_inner = doc.create_text(" after the inner wrapper");
    doc.append_child(outer, after_inner);
    let after = doc.create_text(" after");
    doc.append_child(span, after);
    settle(&mut doc);
    assert_eq!(churn(&mut doc), (0, 0));
    for id in [before, in_block, after_inner, after] {
        assert!(!has_leaf(&doc, id));
        assert!(doc.tree.nodes[id.0].ifc_root.is_some());
    }
    // Three lines, all laid out: the run before the block, the block, and
    // the run after it.
    let line = doc.tree.nodes[block.0].layout.height;
    assert!(line > 0.0);
    assert_eq!(doc.tree.nodes[div.0].layout.height, 3.0 * line);
    assert_eq!(doc.tree.nodes[block.0].layout.y, line);
}

/// In a flex container the same text is a flex item's, laid out by Taffy:
/// it keeps its leaf.
#[test]
fn text_after_a_block_holding_wrapper_in_a_flex_container_keeps_its_leaf() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let flex = doc.create_element("div");
    doc.set_attribute(flex, "style", FLEX);
    doc.append_child(body, flex);
    let w = wrapper(&mut doc, flex);
    let block = doc.create_element("div");
    doc.append_child(w, block);
    let after = doc.create_text("after");
    doc.append_child(flex, after);
    settle(&mut doc);
    assert!(has_leaf(&doc, after));
    assert!(doc.tree.nodes[after.0].layout.width > 0.0);
}

/// Text under a `display: none` element has no box, and gets no leaf
/// (#3175): a `<style>`'s text, a closed menu, a hidden tab. Showing a block
/// container makes its text IFC content directly, so a hide/show toggle
/// makes and frees nothing; each used to make a leaf per text node while
/// hidden and free it on showing.
#[test]
fn hidden_text_gets_no_leaf() {
    fn build(doc: &mut RinchDocument, hidden: bool) -> (NodeId, [NodeId; 3]) {
        let body = doc.body();
        let style = doc.create_element("style");
        let css = doc.create_text("p { margin: 0; }");
        doc.append_child(style, css);
        doc.append_child(body, style);
        let tab = doc.create_element("div");
        let shown = if hidden { "display: none;" } else { BLOCK };
        doc.set_attribute(tab, "style", shown);
        let direct = doc.create_text("direct ");
        doc.append_child(tab, direct);
        let p = doc.create_element("p");
        let in_p = doc.create_text("in a paragraph");
        doc.append_child(p, in_p);
        doc.append_child(tab, p);
        doc.append_child(body, tab);
        (tab, [css, direct, in_p])
    }
    let mut doc = RinchDocument::new();
    let (tab, texts) = build(&mut doc, true);
    settle(&mut doc);
    assert_eq!(churn(&mut doc), (0, 0), "no leaf for hidden text");
    for id in texts {
        assert!(!has_leaf(&doc, id));
        assert_eq!(doc.tree.nodes[id.0].layout.width, 0.0);
    }
    let [css, _direct, in_p] = texts;
    for (style, visible) in [(BLOCK, true), ("display: none;", false), (BLOCK, true)] {
        doc.set_attribute(tab, "style", style);
        settle(&mut doc);
        assert_eq!(churn(&mut doc), (0, 0), "{style}");
        for id in texts {
            assert!(!has_leaf(&doc, id), "{style}");
        }
        assert_eq!(
            doc.tree.nodes[in_p.0].layout.width > 0.0,
            visible,
            "{style}"
        );
        // `direct` is an anonymous box's run, two lines with the paragraph.
        assert_eq!(
            doc.tree.nodes[tab.0].layout.height > 0.0,
            visible,
            "{style}"
        );
        let mut fresh_doc = RinchDocument::new();
        build(&mut fresh_doc, !visible);
        settle(&mut fresh_doc);
        assert_eq!(boxes(&doc), boxes(&fresh_doc), "{style}");
    }
    assert!(!has_leaf(&doc, css));
}

/// A hidden flex container's text gets its leaf when the container is
/// shown, the one structural pass that reaches it; hidden again, the text
/// keeps the leaf it has rather than freeing it, so a further toggle makes
/// and frees nothing.
#[test]
fn hidden_flex_text_gets_its_leaf_when_shown() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let flex = doc.create_element("div");
    doc.set_attribute(flex, "style", "display: none;");
    let t = doc.create_text("a flex item's text");
    doc.append_child(flex, t);
    doc.append_child(body, flex);
    settle(&mut doc);
    assert_eq!(churn(&mut doc), (0, 0));
    assert!(!has_leaf(&doc, t));
    doc.set_attribute(flex, "style", FLEX);
    settle(&mut doc);
    assert_eq!(churn(&mut doc), (1, 0));
    assert!(has_leaf(&doc, t));
    assert!(doc.tree.nodes[t.0].layout.width > 0.0);
    for (style, visible) in [("display: none;", false), (FLEX, true)] {
        doc.set_attribute(flex, "style", style);
        settle(&mut doc);
        assert_eq!(churn(&mut doc), (0, 0), "{style}");
        assert!(has_leaf(&doc, t), "{style}");
        assert_eq!(doc.tree.nodes[t.0].layout.width > 0.0, visible, "{style}");
    }
}

/// The `display: none` can be far above the flex container: showing the
/// ancestor seeds its whole subtree, so the structural pass reaches the
/// flex container's text and gives it its leaf.
#[test]
fn showing_a_hidden_ancestor_gives_a_flex_items_text_its_leaf() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let panel = doc.create_element("div");
    doc.set_attribute(panel, "style", "display: none;");
    let section = doc.create_element("section");
    let flex = doc.create_element("div");
    doc.set_attribute(flex, "style", FLEX);
    let t = doc.create_text("a flex item's text");
    doc.append_child(flex, t);
    doc.append_child(section, flex);
    doc.append_child(panel, section);
    doc.append_child(body, panel);
    settle(&mut doc);
    assert_eq!(churn(&mut doc), (0, 0));
    assert!(!has_leaf(&doc, t));
    doc.set_attribute(panel, "style", BLOCK);
    settle(&mut doc);
    assert_eq!(churn(&mut doc), (1, 0));
    assert!(has_leaf(&doc, t));
    assert!(doc.tree.nodes[t.0].layout.width > 0.0);
}
