//! What the Markdown reader reads past its depth limit is mounted and edited
//! on a 1 MiB stack (#3467).
//!
//! The reader used to nest without end: `">".repeat(5000)` read into a
//! document 5,002 levels deep, and loading it overflowed the stack in the
//! first walker (`Node::rebind`, the view's build). It now keeps at most the
//! HTML reader's limit of containers (`rinch-editor-core`'s
//! `markdown_read_depth_3467` pins the document); this pins the rest of what an
//! editor does with it on the stack a browser's wasm and a Windows main thread
//! have: mount, load again, type in the deepest paragraph, paste the HTML.

use std::cell::RefCell;
use std::rc::Rc;

use rinch_core::dom::mock::MockDomDocument;
use rinch_core::dom::{DomDocument, DomTree, NodeHandle, RenderScope};
use rinch_editor_core::serialize::{doc_from_markdown, node_to_html};
use rinch_editor_core::{Node, PasteContent, Pos, Schema, Selection};
use rinch_editor_view::create_editor;

const STACK: usize = 1 << 20;

/// Far more levels than the reader keeps.
const LEVELS: usize = 5000;

/// The position of the first text inside `node`, whose content starts at
/// `start`. Recursive, so only run on a bounded document.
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

/// Read `md`, mount it, load it again, type in its first text and paste its
/// HTML there, all on a [`STACK`] thread.
fn exercise(md: String) {
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            let doc = doc_from_markdown(&Schema::starter_kit(), &md).expect("reads");
            let dom = Rc::new(RefCell::new(MockDomDocument::new()));
            let body = dom.borrow().body();
            let dyn_dom: Rc<RefCell<dyn DomDocument>> = dom.clone();
            let mut scope = RenderScope::new(dyn_dom.clone(), body);
            let handle = create_editor();
            handle.load_doc(doc);
            let container = handle.mount(&mut scope);
            NodeHandle::new(body, Rc::downgrade(&dyn_dom)).append_child(&container);

            let html = node_to_html(&handle.doc());
            assert!(handle.load_html(&html));
            let at = first_text(&handle.doc(), 0).expect("a text");
            handle.set_selection(Selection::text(Pos(at + 1), Pos(at + 1)));
            assert!(handle.insert_text("x"));
            assert!(node_to_html(&handle.doc()).contains("dxeep"));
            assert!(handle.paste(&PasteContent {
                html: Some(html),
                text: None,
            }));
        })
        .unwrap()
        .join()
        .expect("the editor ran out of stack, or failed");
}

#[test]
fn deep_markdown_quotes_mount_and_edit_in_one_megabyte() {
    exercise(format!("{} deep\n\nafter\n", ">".repeat(LEVELS)));
}

#[test]
fn deep_markdown_lists_mount_and_edit_in_one_megabyte() {
    // Each level indented under the previous item's content; 600 levels, as
    // the indentation grows with the square of the depth.
    let mut md = String::new();
    for i in 0..600 {
        md.push_str(&"  ".repeat(i));
        md.push_str("- deep\n");
    }
    md.push_str("\nafter\n");
    exercise(md);
}

#[test]
fn deep_markdown_list_markers_mount_and_edit_in_one_megabyte() {
    // `- - - … deep`: every marker opens a list in the item before it.
    exercise(format!("{}deep\n\nafter\n", "- ".repeat(LEVELS)));
}
