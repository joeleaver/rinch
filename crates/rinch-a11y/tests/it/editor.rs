//! An editor's tree merged under its container (design 5). The trees here
//! are built by hand in the editor's own ids, the shape
//! `rinch_editor_core::a11y::build_tree_update` gives.

use accesskit::{
    Action, Node, NodeId, Role, TextPosition, TextSelection, Tree, TreeId, TreeUpdate,
};

use crate::support::Harness;

const RUN: u64 = 1 << 62;

/// A document of `paragraphs`, each one paragraph with a text run, and the
/// caret in the first at `caret`.
fn editor_tree(paragraphs: &[&str], caret: usize) -> TreeUpdate {
    let mut nodes = Vec::new();
    let mut root = Node::new(Role::Document);
    let mut pos = 0u64;
    let mut first_run = None;
    for text in paragraphs {
        let id = NodeId(pos + 1);
        let run_id = NodeId(RUN | (pos + 1));
        first_run.get_or_insert(run_id);
        let mut run = Node::new(Role::TextRun);
        run.set_value(*text);
        run.set_character_lengths(vec![1; text.len()]);
        let mut p = Node::new(Role::Paragraph);
        p.push_child(run_id);
        nodes.push((run_id, run));
        nodes.push((id, p));
        root.push_child(id);
        pos += text.len() as u64 + 2;
    }
    let at = TextPosition {
        node: first_run.unwrap(),
        character_index: caret,
    };
    root.set_text_selection(TextSelection {
        anchor: at,
        focus: at,
    });
    root.add_action(Action::Focus);
    nodes.push((NodeId(0), root));
    TreeUpdate {
        nodes,
        tree: Some(Tree::new(NodeId(0))),
        tree_id: TreeId::ROOT,
        focus: NodeId(0),
    }
}

#[test]
fn the_container_becomes_the_editors_root_and_its_dom_is_not_exposed() {
    let mut h = Harness::new(
        r#"<div id="ed" aria-label="Notes"><p>rendered one</p><p>rendered two</p></div>"#,
    );
    let ed = h.by_selector("#ed");
    h.set_editor(ed, editor_tree(&["Hello", "World"], 2));
    h.sync();
    let node = h.node("#ed");
    assert_eq!(node.role(), Role::Document);
    assert_eq!(node.label().as_deref(), Some("Notes"));
    let paragraphs: Vec<_> = node.children().collect();
    assert_eq!(paragraphs.len(), 2);
    let run = paragraphs[0].children().next().unwrap();
    assert_eq!(run.role(), Role::TextRun);
    assert_eq!(run.value().as_deref(), Some("Hello"));
    // The caret's ids are the window's.
    let sel = node.data().text_selection().unwrap();
    assert_eq!(sel.focus.node, h.local(&run));
    assert_eq!(
        h.a11y.editor_target(h.local(&run)),
        Some((ed, NodeId(RUN | 1)))
    );
    // A selection a screen reader asks for comes back in the editor's ids.
    let second = paragraphs[1].children().next().unwrap();
    let asked = accesskit::TextSelection {
        anchor: accesskit::TextPosition {
            node: h.local(&run),
            character_index: 1,
        },
        focus: accesskit::TextPosition {
            node: h.local(&second),
            character_index: 3,
        },
    };
    let (container, local) = h.a11y.editor_selection(&asked).unwrap();
    assert_eq!(container, ed);
    assert_eq!(
        (local.anchor.node, local.anchor.character_index),
        (NodeId(RUN | 1), 1)
    );
    assert_eq!(
        (local.focus.node, local.focus.character_index),
        (NodeId(RUN | 8), 3)
    );
    // The rendered paragraphs are not in the tree twice.
    assert!(h.with_role(Role::Paragraph).len() == 2);
}

#[test]
fn an_edit_sends_only_the_editor_nodes_that_changed() {
    let mut h = Harness::new(r#"<div id="ed"></div>"#);
    let ed = h.by_selector("#ed");
    h.set_editor(ed, editor_tree(&["Hello", "World"], 0));
    h.sync();
    // One paragraph's text changed and the caret moved: its run, and the
    // container for the selection.
    h.set_editor(ed, editor_tree(&["Hellx", "World"], 3));
    assert_eq!(h.sync(), Some(2));
    let node = h.node("#ed");
    let p = node.children().next().unwrap();
    let run = p.children().next().unwrap();
    assert_eq!(
        h.a11y.editor_target(h.local(&run)),
        Some((ed, NodeId(RUN | 1)))
    );
    assert_eq!(run.value().as_deref(), Some("Hellx"));
}

#[test]
fn an_editor_inside_a_container_that_is_not_emitted_sends_nothing() {
    let mut h = Harness::new(r#"<div id="outer"><div id="inner"></div></div>"#);
    let outer = h.by_selector("#outer");
    let inner = h.by_selector("#inner");
    h.set_editor(outer, editor_tree(&["Outer"], 0));
    h.set_editor(inner, editor_tree(&["Nested"], 0));
    h.sync();
    let runs: Vec<_> = h
        .with_role(Role::TextRun)
        .iter()
        .map(|r| r.value().unwrap().to_string())
        .collect();
    assert_eq!(runs, ["Outer"]);
}

#[test]
fn a_removed_editor_exposes_its_dom_again_and_a_leaving_container_takes_its_nodes() {
    let mut h = Harness::new(r#"<div id="host"><div id="ed"><p>dom text</p></div></div>"#);
    let ed = h.by_selector("#ed");
    h.set_editor(ed, editor_tree(&["Model"], 0));
    h.sync();
    h.remove_editor(ed);
    h.sync();
    assert_eq!(h.with_role(Role::Paragraph).len(), 1);
    assert!(h.with_role(Role::TextRun).is_empty());
    // Back as an editor, then the container leaves the document.
    h.set_editor(ed, editor_tree(&["Model"], 0));
    h.sync();
    h.focus = Some(ed);
    h.sync();
    let host = h.dom("#host");
    let ed_dom = h.dom("#ed");
    rinch_core::dom::DomTree::remove_child(&mut h.doc, host, ed_dom);
    h.sync();
    assert!(h.with_role(Role::TextRun).is_empty());
    // The focus was in the editor that left: it is the window's again.
    assert_eq!(h.focus_id(), Some(rinch_a11y::ROOT));
}
