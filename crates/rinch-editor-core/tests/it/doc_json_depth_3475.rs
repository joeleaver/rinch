//! `Schema::node_from_doc` and nesting (#3475): a `DocNode` comes from storage
//! or the network, so it can be nested to any depth. One more than
//! `serialize::MAX_DEPTH` containers deep is refused with an error, on a 1 MiB
//! stack (a browser's wasm stack, a Windows main thread), where the old
//! recursive build overflowed; one at the limit loads, writes back to a
//! `DocNode` and to HTML, and loads again, on the same stack.

use rinch_editor_core::serialize::{DocNode, MAX_DEPTH, node_to_html};
use rinch_editor_core::{EditorError, Schema};

/// The stack each case runs on.
const STACK: usize = 1 << 20;

/// More levels than anything keeps.
const DEEP: usize = 5000;

fn node(ty: &str, content: Vec<DocNode>) -> DocNode {
    DocNode {
        node_type: ty.into(),
        attrs: Default::default(),
        content,
        text: None,
        marks: Vec::new(),
    }
}

fn paragraph(text: &str) -> DocNode {
    let mut t = node("text", Vec::new());
    t.text = Some(text.into());
    node("paragraph", vec![t])
}

/// A document holding `levels` of `wrap` (outermost first, each type around
/// the next) around a paragraph. Built from the inside out, without recursion.
fn nested(wrap: &[&str], levels: usize) -> DocNode {
    let mut inner = paragraph("deep");
    for _ in 0..levels {
        for ty in wrap.iter().rev() {
            inner = node(ty, vec![inner]);
        }
    }
    node("doc", vec![inner, paragraph("after")])
}

/// Drop `doc` a level at a time: a `DocNode`'s own drop recurses, and at
/// thousands of levels it alone would overflow the small stack.
fn dismantle(doc: DocNode) {
    let mut stack = vec![doc];
    while let Some(mut n) = stack.pop() {
        stack.append(&mut n.content);
    }
}

fn on_small_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

/// Each shape the readers nest, as `DocNode` containers: each entry is one
/// level of the shape and how many containers it costs.
const SHAPES: [(&[&str], usize); 3] = [
    (&["blockquote"], 1),
    (&["bullet_list", "list_item"], 2),
    (&["table", "table_row", "table_cell"], 3),
];

#[test]
fn a_doc_node_past_the_limit_is_refused_on_a_small_stack() {
    on_small_stack(|| {
        let schema = Schema::starter_kit();
        for (wrap, cost) in SHAPES {
            for levels in [MAX_DEPTH / cost + 1, DEEP / cost] {
                let doc = nested(wrap, levels);
                let err = schema.node_from_doc(&doc).unwrap_err();
                assert!(
                    matches!(&err, EditorError::SchemaValidation(m)
                        if m.contains(&format!("nested more than {MAX_DEPTH} containers deep"))),
                    "{wrap:?} x{levels}: {err}"
                );
                dismantle(doc);
            }
        }
    });
}

#[test]
fn a_doc_node_at_the_limit_loads_and_writes_on_a_small_stack() {
    on_small_stack(|| {
        let schema = Schema::starter_kit();
        for (wrap, cost) in SHAPES {
            let levels = MAX_DEPTH / cost;
            let doc = nested(wrap, levels);
            let loaded = schema
                .node_from_doc(&doc)
                .unwrap_or_else(|e| panic!("{wrap:?} x{levels}: {e}"));
            dismantle(doc);
            let written = loaded.to_doc().unwrap();
            let again = schema.node_from_doc(&written).unwrap();
            dismantle(written);
            assert_eq!(again, loaded, "{wrap:?}");
            let html = node_to_html(&loaded);
            assert!(html.contains("deep") && html.contains("after"), "{wrap:?}");
        }
    });
}

/// The limit counts containers, not nodes: the root, the textblock and its
/// text are free, and a paragraph at the limit holds marks and inline nodes
/// like any other.
#[test]
fn the_limit_counts_containers_below_the_root() {
    let schema = Schema::starter_kit();
    let at = nested(&["blockquote"], MAX_DEPTH);
    assert!(schema.node_from_doc(&at).is_ok());
    // A container that is not the root counts wherever it is: one more quote
    // around the bottom paragraph is one too many.
    let past = nested(&["blockquote"], MAX_DEPTH + 1);
    assert!(schema.node_from_doc(&past).is_err());
    // A root that is not a document is not counted either.
    let mut quote = paragraph("deep");
    for _ in 0..MAX_DEPTH + 1 {
        quote = node("blockquote", vec![quote]);
    }
    assert!(schema.node_from_doc(&quote).is_ok());
    quote = node("blockquote", vec![quote]);
    assert!(schema.node_from_doc(&quote).is_err());
}

/// Shapes no valid document has, as `nested` builds them: each entry is one
/// level of the shape and how many levels it costs. Below the root, only a
/// childless leaf and a textblock with no textblock above it are free, so
/// once inside a textblock everything but text pays, and a level of a shape
/// that alternates a container (or a leaf holding children) with a textblock
/// costs two, as its real nesting does.
const INVALID_SHAPES: [(&[&str], usize); 5] = [
    (&["paragraph"], 1),
    (&["horizontal_rule"], 1),
    (&["blockquote", "paragraph"], 2),
    (&["paragraph", "blockquote"], 2),
    (&["paragraph", "hard_break"], 2),
];

/// The load checks no node's content against the schema, so a level counts
/// for shapes no valid document has too: textblocks nested in textblocks or
/// in what a textblock holds, and leaves that hold children. None nests past
/// the limit for free, and one at the limit is no deeper than the walkers
/// after the load handle: it writes back to a `DocNode` and to HTML, and
/// drops, on the small stack.
#[test]
fn invalid_shapes_pay_for_their_levels_too() {
    on_small_stack(|| {
        let schema = Schema::starter_kit();
        for (wrap, cost) in INVALID_SHAPES {
            let limit = MAX_DEPTH / cost;
            for levels in [limit + 1, DEEP / cost] {
                let doc = nested(wrap, levels);
                let err = schema.node_from_doc(&doc).unwrap_err();
                assert!(
                    matches!(&err, EditorError::SchemaValidation(m)
                        if m.contains(&format!("nested more than {MAX_DEPTH} containers deep"))),
                    "{wrap:?} x{levels}: {err}"
                );
                dismantle(doc);
            }
            let doc = nested(wrap, limit);
            let loaded = schema
                .node_from_doc(&doc)
                .unwrap_or_else(|e| panic!("{wrap:?} x{limit}: {e}"));
            dismantle(doc);
            let written = loaded.to_doc().unwrap();
            let again = schema.node_from_doc(&written).unwrap();
            dismantle(written);
            assert_eq!(again, loaded, "{wrap:?}");
            // The HTML writer writes a leaf without its children, so only the
            // paragraph after the deep one is in every shape's HTML.
            let html = node_to_html(&loaded);
            assert!(html.contains("after"), "{wrap:?}");
        }
    });
}
