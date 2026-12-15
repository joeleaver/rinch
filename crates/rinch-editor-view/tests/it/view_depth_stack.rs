//! The editor at the HTML reader's depth limit, on a 1 MiB stack (#3439).
//!
//! The reader builds a tree at most 192 elements deep (`html_tree::MAX_DEPTH`),
//! and everything that walks a document recurses once or more per level. The
//! reader itself is pinned on a 1 MiB stack by
//! `the_depth_limit_reads_on_a_small_stack` (`rinch-editor-core`); this pins
//! the rest of what an editor does with such a document: mounting it (the
//! view's `build`, and `Node::rebind`), loading it again, typing in its
//! deepest paragraph and pasting the source into it (the view's
//! `update`/`diff_children`, the step's `replace_outer`), with and without a
//! node view at the bottom (which sends every level through
//! `diff_stretch_keyed`).
//!
//! 1 MiB is a browser's wasm stack and a Windows main thread; a spawned thread
//! has 2 MiB. Before #3439, in this crate's test build (unoptimized, debug
//! info, x86-64), mounting nested lists at the limit took 1.07 MB and typing in
//! one 2.7 MB: a level of the view's `update` and `diff_children` took 7 KB.
//! Now each case but `<ul><ul>` fits in 480 KB; that one needs about 720 KB,
//! for the reader's pass over the pasted source.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rinch_core::dom::mock::MockDomDocument;
use rinch_core::dom::{DomDocument, DomTree, NodeHandle, RenderScope};
use rinch_editor_core::serialize::node_to_html;
use rinch_editor_core::{Node, PasteContent, Pos, Selection};
use rinch_editor_view::{NodeViewCtx, NodeViewSpec, create_editor};

/// The stack each case runs on.
const STACK: usize = 1 << 20;

/// More levels than the reader keeps, so each document is at the limit.
const LEVELS: usize = 3000;

/// `levels` of `open` around `inner`, then a paragraph.
fn nested(open: &str, levels: usize, inner: &str) -> String {
    let close: String = open
        .trim_start_matches('<')
        .trim_end_matches('>')
        .split("><")
        .collect::<Vec<_>>()
        .iter()
        .rev()
        .map(|tag| format!("</{tag}>"))
        .collect();
    format!(
        "{}{inner}{}<p>after</p>",
        open.repeat(levels),
        close.repeat(levels)
    )
}

/// The position of the first text inside `node`, whose content starts at
/// `start`.
fn first_text(node: &Node, start: usize) -> Option<usize> {
    let mut at = start;
    for child in node.content().children() {
        if child.text().is_some() {
            return Some(at);
        }
        if let Some(found) = first_text(child, at + 1) {
            return Some(found);
        }
        at += child.node_size();
    }
    None
}

/// How many elements deep `node` is along its first children.
fn depth(node: &Node) -> usize {
    let mut d = 0;
    let mut at = node.clone();
    while at.child_count() > 0 && at.text().is_none() {
        at = at.child(0).clone();
        d += 1;
    }
    d
}

/// Mount `src` in an editor, load it again, type in its first text and paste
/// `src` there, all on a [`STACK`] thread.
fn exercise(src: String, node_view: bool) {
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            let dom = Rc::new(RefCell::new(MockDomDocument::new()));
            let body = dom.borrow().body();
            let dyn_dom: Rc<RefCell<dyn DomDocument>> = dom.clone();
            let mut scope = RenderScope::new(dyn_dom.clone(), body);
            let handle = create_editor();
            let views = Rc::new(Cell::new(0));
            if node_view {
                let counted = views.clone();
                handle
                    .register_node_view(NodeViewSpec::new(
                        "embed",
                        move |scope: &mut RenderScope, _: NodeViewCtx| {
                            counted.set(counted.get() + 1);
                            scope.create_element("div")
                        },
                    ))
                    .keep();
            }
            assert!(handle.load_html(&src));
            let doc = handle.doc();
            assert!(depth(&doc) > 150, "the document is {} deep", depth(&doc));
            let container = handle.mount(&mut scope);
            NodeHandle::new(body, Rc::downgrade(&dyn_dom)).append_child(&container);
            // A positive control: the node view is drawn, so each level's
            // children are diffed through `diff_stretch_keyed`.
            assert_eq!(views.get() > 0, node_view, "node views drawn");

            assert!(handle.load_html(&node_to_html(&doc)));
            let at = first_text(&handle.doc(), 0).expect("a text");
            handle.set_selection(Selection::text(Pos(at + 1), Pos(at + 1)));
            assert!(handle.insert_text("x"));
            assert!(node_to_html(&handle.doc()).contains("dxeep"));
            assert!(handle.paste(&PasteContent {
                html: Some(src),
                text: None,
            }));
        })
        .unwrap()
        .join()
        .expect("the editor ran out of stack, or failed");
}

#[test]
fn nested_lists_at_the_depth_limit_fit_in_one_megabyte() {
    exercise(nested("<ul><li>", LEVELS, "<p>deep</p>"), false);
}

#[test]
fn bare_nested_lists_at_the_depth_limit_fit_in_one_megabyte() {
    // `<ul><ul>`: the reader's costliest shape, three model levels each.
    exercise(nested("<ul>", LEVELS, "deep"), false);
}

#[test]
fn nested_quotes_at_the_depth_limit_fit_in_one_megabyte() {
    exercise(nested("<blockquote>", LEVELS, "<p>deep</p>"), false);
}

#[test]
fn nested_tables_at_the_depth_limit_fit_in_one_megabyte() {
    exercise(nested("<table><tr><td>", LEVELS, "<p>deep</p>"), false);
}

#[test]
fn a_node_view_at_the_depth_limit_fits_in_one_megabyte() {
    exercise(
        nested(
            "<blockquote>",
            LEVELS,
            r#"<p>deep</p><div data-pm-type="embed"></div>"#,
        ),
        true,
    );
}
