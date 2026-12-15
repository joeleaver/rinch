//! `Node`'s unit tests.

use crate::Schema;
use crate::model::Fragment;
use crate::pos::Pos;

/// doc(paragraph("hi"))
fn simple_doc() -> (Schema, crate::model::Node) {
    let s = Schema::starter_kit();
    let para = s
        .branch("paragraph", Fragment::from_node(s.text("hi").unwrap()))
        .unwrap();
    let doc = s.branch("doc", Fragment::from_node(para)).unwrap();
    (s, doc)
}

#[test]
fn node_sizes() {
    let s = Schema::starter_kit();
    // text "hi" -> 2 chars
    assert_eq!(s.text("hi").unwrap().node_size(), 2);
    // empty paragraph -> open + close = 2
    let empty_p = s.branch("paragraph", Fragment::empty()).unwrap();
    assert_eq!(empty_p.node_size(), 2);
    assert_eq!(empty_p.content_size(), 0);
    // paragraph("hi") -> 2 + 2 = 4
    let p = s
        .branch("paragraph", Fragment::from_node(s.text("hi").unwrap()))
        .unwrap();
    assert_eq!(p.node_size(), 4);
    // hr is a leaf atom -> 1
    let hr = s.branch("horizontal_rule", Fragment::empty()).unwrap();
    assert_eq!(hr.node_size(), 1);
}

#[test]
fn text_size_counts_chars_not_bytes() {
    let s = Schema::starter_kit();
    // "café" is 5 bytes but 4 chars; "🎉" is 4 bytes, 1 char.
    assert_eq!(s.text("café").unwrap().node_size(), 4);
    assert_eq!(s.text("🎉").unwrap().node_size(), 1);
    assert_eq!(s.text("a🎉b").unwrap().node_size(), 3);
}

#[test]
fn doc_content_size() {
    let (_s, doc) = simple_doc();
    // paragraph occupies 4, doc content size = 4, valid positions 0..=4
    assert_eq!(doc.content_size(), 4);
}

#[test]
fn resolve_top_level_boundaries() {
    let (_s, doc) = simple_doc();
    // pos 0: before the paragraph, at doc depth 0
    let r0 = doc.resolve(Pos(0)).unwrap();
    assert_eq!(r0.depth(), 0);
    assert_eq!(r0.parent().type_name(), "doc");
    assert_eq!(r0.index(0), 0);

    // pos 4: after the paragraph, at doc depth 0
    let r4 = doc.resolve(Pos(4)).unwrap();
    assert_eq!(r4.depth(), 0);
    assert_eq!(r4.parent().type_name(), "doc");
    assert_eq!(r4.index(0), 1); // after the only child
}

#[test]
fn resolve_inside_text() {
    let (_s, doc) = simple_doc();
    // pos 1: inside paragraph, before "h"
    let r1 = doc.resolve(Pos(1)).unwrap();
    assert_eq!(r1.depth(), 1);
    assert_eq!(r1.parent().type_name(), "paragraph");
    assert_eq!(r1.parent_offset(), 0);

    // pos 2: between 'h' and 'i'
    let r2 = doc.resolve(Pos(2)).unwrap();
    assert_eq!(r2.depth(), 1);
    assert_eq!(r2.parent().type_name(), "paragraph");
    assert_eq!(r2.parent_offset(), 1);

    // pos 3: after "hi", still inside paragraph
    let r3 = doc.resolve(Pos(3)).unwrap();
    assert_eq!(r3.depth(), 1);
    assert_eq!(r3.parent().type_name(), "paragraph");
    assert_eq!(r3.parent_offset(), 2);
}

#[test]
fn resolve_positions_and_geometry() {
    let (_s, doc) = simple_doc();
    let r2 = doc.resolve(Pos(2)).unwrap();
    // node at depth 1 is the paragraph; its content starts at doc pos 1
    assert_eq!(r2.start(1), 1);
    assert_eq!(r2.end(1), 3); // content "hi" ends at 3 (before the close token)
    assert_eq!(r2.before(1), Some(0)); // paragraph open token at 0
    assert_eq!(r2.after(1), Some(4)); // paragraph occupies 0..4
    assert_eq!(r2.start(0), 0); // doc content starts at 0
}

#[test]
fn resolve_nested_blockquote() {
    // doc(blockquote(paragraph("hi")))
    let s = Schema::starter_kit();
    let para = s
        .branch("paragraph", Fragment::from_node(s.text("hi").unwrap()))
        .unwrap();
    let bq = s.branch("blockquote", Fragment::from_node(para)).unwrap();
    let doc = s.branch("doc", Fragment::from_node(bq)).unwrap();
    // blockquote nodeSize = 2 + paragraph(4) = 6; doc content size = 6
    assert_eq!(doc.content_size(), 6);
    // pos 2: inside paragraph before "h" -> depth 2 (doc > blockquote > paragraph)
    let r = doc.resolve(Pos(2)).unwrap();
    assert_eq!(r.depth(), 2);
    assert_eq!(r.node(0).type_name(), "doc");
    assert_eq!(r.node(1).type_name(), "blockquote");
    assert_eq!(r.node(2).type_name(), "paragraph");
    assert_eq!(r.parent_offset(), 0);
    // paragraph content starts at doc pos 2
    assert_eq!(r.start(2), 2);
}

#[test]
fn resolve_two_paragraphs() {
    // doc(paragraph("ab"), paragraph("c"))
    let s = Schema::starter_kit();
    let p1 = s
        .branch("paragraph", Fragment::from_node(s.text("ab").unwrap()))
        .unwrap();
    let p2 = s
        .branch("paragraph", Fragment::from_node(s.text("c").unwrap()))
        .unwrap();
    let doc = s
        .branch("doc", Fragment::from_children(vec![p1, p2]))
        .unwrap();
    // p1 = 2+2 = 4 (0..4), p2 = 2+1 = 3 (4..7); content size 7
    assert_eq!(doc.content_size(), 7);
    // pos 4 is the boundary between the two paragraphs at doc depth 0
    let r4 = doc.resolve(Pos(4)).unwrap();
    assert_eq!(r4.depth(), 0);
    assert_eq!(r4.index(0), 1); // gap after first paragraph
    // pos 5 is inside the second paragraph, before "c"
    let r5 = doc.resolve(Pos(5)).unwrap();
    assert_eq!(r5.depth(), 1);
    assert_eq!(r5.parent().type_name(), "paragraph");
    assert_eq!(r5.parent_offset(), 0);
}

#[test]
fn resolve_out_of_range_errs() {
    let (_s, doc) = simple_doc();
    assert!(doc.resolve(Pos(5)).is_err()); // content size is 4
}

#[test]
fn ptr_eq_fast_path_and_structural_eq() {
    let s = Schema::starter_kit();
    let a = s.text("hi").unwrap();
    let b = a.clone();
    assert!(a.same_ref(&b)); // clone shares the Rc
    let c = s.text("hi").unwrap();
    assert!(!a.same_ref(&c)); // distinct allocation
    assert_eq!(a, c); // but structurally equal
    assert_ne!(a, s.text("ho").unwrap());
}

#[test]
fn text_node_inside_runs_and_at_seam() {
    // doc(paragraph(text "ab", text "cd")) — two adjacent runs
    let s = Schema::starter_kit();
    let para = s
        .branch(
            "paragraph",
            Fragment::from_children(vec![s.text("ab").unwrap(), s.text("cd").unwrap()]),
        )
        .unwrap();
    let doc = s.branch("doc", Fragment::from_node(para)).unwrap();
    assert_eq!(doc.content_size(), 6); // paragraph nodeSize 2 + 4

    let tn = |p: usize| {
        doc.resolve(Pos(p))
            .unwrap()
            .text_node()
            .map(|(n, off)| (n.text().unwrap().to_string(), off))
    };
    assert_eq!(tn(1), Some(("ab".into(), 0))); // left edge of first run
    assert_eq!(tn(2), Some(("ab".into(), 1))); // between a and b
    assert_eq!(tn(3), Some(("cd".into(), 0))); // seam -> left edge of next run
    assert_eq!(tn(4), Some(("cd".into(), 1))); // between c and d
    assert_eq!(tn(5), None); // end of last run / end of paragraph
}

#[test]
fn text_node_empty_paragraph_is_none() {
    let s = Schema::starter_kit();
    let para = s.branch("paragraph", Fragment::empty()).unwrap();
    let doc = s.branch("doc", Fragment::from_node(para)).unwrap();
    // pos 1 is the only interior position of the empty paragraph
    assert!(doc.resolve(Pos(1)).unwrap().text_node().is_none());
}

#[test]
fn resolve_multibyte_nested_boundary() {
    // doc(blockquote(paragraph("héllo"))) — é is multibyte but ONE char
    let s = Schema::starter_kit();
    let para = s
        .branch("paragraph", Fragment::from_node(s.text("héllo").unwrap()))
        .unwrap();
    let bq = s.branch("blockquote", Fragment::from_node(para)).unwrap();
    let doc = s.branch("doc", Fragment::from_node(bq)).unwrap();
    assert_eq!(doc.content_size(), 9); // paragraph 2+5, blockquote 2+7

    // pos 5: inside the text after "hél" (3 chars) -> depth 2, parent_offset 3
    let r = doc.resolve(Pos(5)).unwrap();
    assert_eq!(r.depth(), 2);
    assert_eq!(r.parent_offset(), 3);
    let (n, off) = r.text_node().unwrap();
    assert_eq!((n.text(), off), (Some("héllo"), 3));

    // pos 8: gap after the paragraph, still inside the blockquote
    let g = doc.resolve(Pos(8)).unwrap();
    assert_eq!(g.depth(), 1);
    assert_eq!(g.parent().type_name(), "blockquote");
    assert_eq!(g.index(1), 1);
}

#[test]
fn slice_within_one_textblock_is_flat() {
    // doc(paragraph("abcd")); slice 2..3 = "b"? positions: 0 open p,1 a,2 b,3 c,4 d,5 close
    let s = Schema::starter_kit();
    let para = s
        .branch("paragraph", Fragment::from_node(s.text("abcd").unwrap()))
        .unwrap();
    let doc = s.branch("doc", Fragment::from_node(para)).unwrap();
    // pos 2..4 -> chars "bc", inside the single paragraph -> open depths 0
    let slice = doc.slice(2, 4).unwrap();
    assert_eq!(slice.open_start, 0);
    assert_eq!(slice.open_end, 0);
    assert_eq!(slice.content.child(0).text(), Some("bc"));
    assert_eq!(slice.size(), 2);
}

#[test]
fn slice_spanning_two_paragraphs_is_open_on_both_sides() {
    // doc(paragraph("ab"), paragraph("cd")); positions:
    // 0 [p1 1 a 2 b 3] 4 [p2 5 c 6 d 7] 8 -- content size 8
    let s = Schema::starter_kit();
    let p1 = s
        .branch("paragraph", Fragment::from_node(s.text("ab").unwrap()))
        .unwrap();
    let p2 = s
        .branch("paragraph", Fragment::from_node(s.text("cd").unwrap()))
        .unwrap();
    let doc = s
        .branch("doc", Fragment::from_children(vec![p1, p2]))
        .unwrap();
    // slice 2..6 : "b" .. "c", crossing the paragraph boundary -> open 1/1
    let slice = doc.slice(2, 6).unwrap();
    assert_eq!((slice.open_start, slice.open_end), (1, 1));
    assert_eq!(slice.content.child_count(), 2);
    assert_eq!(slice.content.child(0).child(0).text(), Some("b"));
    assert_eq!(slice.content.child(1).child(0).text(), Some("c"));
    // slice.size() = content.size() - open_start - open_end
    assert_eq!(slice.size(), slice.content.size() - 2);
}

#[test]
fn slice_empty_range_is_empty() {
    let s = Schema::starter_kit();
    let para = s
        .branch("paragraph", Fragment::from_node(s.text("abcd").unwrap()))
        .unwrap();
    let doc = s.branch("doc", Fragment::from_node(para)).unwrap();
    assert!(doc.slice(2, 2).unwrap().is_empty());
}

#[test]
fn resolved_text_offset_and_neighbors() {
    // doc(paragraph("abcd"))
    let s = Schema::starter_kit();
    let para = s
        .branch("paragraph", Fragment::from_node(s.text("abcd").unwrap()))
        .unwrap();
    let doc = s.branch("doc", Fragment::from_node(para)).unwrap();
    let r = doc.resolve(Pos(3)).unwrap(); // between b and c (offset 2 into text)
    assert_eq!(r.text_offset(), 2);
    // node_before -> "ab", node_after -> "cd"
    assert_eq!(r.node_before().unwrap().text(), Some("ab"));
    assert_eq!(r.node_after().unwrap().text(), Some("cd"));
}

#[test]
fn resolved_neighbors_at_block_boundary() {
    // doc(paragraph("ab"), paragraph("cd")); pos 4 = the gap between paragraphs
    let s = Schema::starter_kit();
    let p1 = s
        .branch("paragraph", Fragment::from_node(s.text("ab").unwrap()))
        .unwrap();
    let p2 = s
        .branch("paragraph", Fragment::from_node(s.text("cd").unwrap()))
        .unwrap();
    let doc = s
        .branch("doc", Fragment::from_children(vec![p1, p2]))
        .unwrap();
    let r = doc.resolve(Pos(4)).unwrap();
    assert_eq!(r.text_offset(), 0);
    assert_eq!(r.node_before().unwrap().type_name(), "paragraph");
    assert_eq!(r.node_after().unwrap().type_name(), "paragraph");
    // shared_depth between pos 4 and a pos inside p2 is the doc (0)
    assert_eq!(r.shared_depth(Pos(6)), 0);
}

#[test]
fn empty_content_expression_is_a_leaf() {
    // A node declared with content "" accepts no children and is sized as a
    // leaf (size 1). is_leaf is the single source of truth (the content match),
    // so sizing and content-validation agree.
    use crate::NodeSpec;
    let s = Schema::builder()
        .node("doc", NodeSpec::builder("doc").content("block+").build())
        .node(
            "spacer",
            NodeSpec::builder("spacer")
                .content("")
                .group("block")
                .build(),
        )
        .node(
            "text",
            NodeSpec::builder("text").group("inline").inline().build(),
        )
        .build();
    assert!(s.node_type("spacer").unwrap().is_leaf());
    assert_eq!(
        s.branch("spacer", Fragment::empty()).unwrap().node_size(),
        1
    );
}

mod rebind_tests {
    use super::*;
    use crate::EditorError;
    use crate::model::{AttrValue, Attrs, Mark, Node};

    /// A paragraph of bold "hi", built on `s`.
    fn bold_para(s: &Schema) -> Node {
        let bold = s.mark_type("bold").unwrap().clone();
        let text = s
            .text_with_marks("hi", vec![Mark::new(bold, Attrs::new())])
            .unwrap();
        s.branch("paragraph", Fragment::from_node(text)).unwrap()
    }

    /// #440: a node built by one `Schema` instance carries `NodeType`/
    /// `MarkType` handles that are never `Rc::ptr_eq`-equal to another
    /// instance's, even one built from the identical starter kit spec.
    /// `rebind` onto the second schema must produce a node whose types
    /// (and the bold mark's type) ARE that second schema's own handles.
    #[test]
    fn rebind_onto_a_different_schema_matches_types_by_name() {
        let a = Schema::starter_kit();
        let b = Schema::starter_kit();
        let foreign = bold_para(&a);

        // Before rebinding, the foreign node's types do not belong to `b`.
        assert_ne!(*foreign.node_type(), *b.node_type("paragraph").unwrap());

        let rebound = foreign.rebind(&b).unwrap();
        assert_eq!(*rebound.node_type(), *b.node_type("paragraph").unwrap());
        let text = rebound.child(0);
        assert_eq!(*text.node_type(), *b.node_type("text").unwrap());
        assert_eq!(text.text(), Some("hi"));
        assert_eq!(text.marks().len(), 1, "the bold mark survives rebinding");
        assert_eq!(
            text.marks()[0].typ,
            *b.mark_type("bold").unwrap(),
            "the rebound mark's type is `b`'s own handle, not `a`'s"
        );
    }

    /// The mutant this kills: `is_mark_active`/`Transform::add_mark`
    /// compare `MarkType`s by `Rc::ptr_eq`. Without the rebind, the
    /// foreign mark above would never compare equal to anything `b`
    /// builds — exactly the #440 corruption. This asserts the positive
    /// side directly, independent of the editor-view harness.
    #[test]
    fn rebound_mark_type_is_ptr_eq_to_the_target_schemas_own_handle() {
        let a = Schema::starter_kit();
        let b = Schema::starter_kit();
        let foreign = bold_para(&a);
        let rebound = foreign.rebind(&b).unwrap();
        let mark_typ = &rebound.child(0).marks()[0].typ;
        // NodeType/MarkType's PartialEq IS Rc::ptr_eq (model/types.rs).
        assert_eq!(mark_typ, b.mark_type("bold").unwrap());
    }

    /// A node already built by the target schema costs no rebuild: `rebind`
    /// returns the exact same `Rc` (`same_ref`), not a structurally-equal
    /// copy. This is the collaboration-guest-join and ordinary same-editor
    /// `load_doc` case (#1245), which must stay cheap.
    #[test]
    fn rebind_onto_its_own_schema_is_a_cheap_no_op() {
        let s = Schema::starter_kit();
        let doc = bold_para(&s);
        let rebound = doc.rebind(&s).unwrap();
        assert!(
            rebound.same_ref(&doc),
            "a node already on this schema must not be rebuilt"
        );
    }

    /// A node whose type doesn't exist in the target schema is a hard,
    /// loud error (matching `Schema::node_from_doc`'s contract for the
    /// wire format) rather than a silent drop or panic.
    #[test]
    fn rebind_onto_a_schema_missing_the_node_type_errors() {
        let a = Schema::starter_kit();
        let minimal = Schema::builder()
            .node(
                "doc",
                crate::NodeSpec::builder("doc").content("text*").build(),
            )
            .node(
                "text",
                crate::NodeSpec::builder("text")
                    .group("inline")
                    .inline()
                    .build(),
            )
            .build();
        let foreign = bold_para(&a);
        assert!(matches!(
            foreign.rebind(&minimal),
            Err(EditorError::SchemaValidation(_))
        ));
    }

    /// A mark whose attrs the target schema's spec declares is preserved
    /// by value, through the same type-by-name match, not dropped.
    #[test]
    fn rebind_preserves_mark_attrs() {
        let a = Schema::starter_kit();
        let b = Schema::starter_kit();
        let link = a.mark_type("link").unwrap().clone();
        let attrs = Attrs::from_iter([("href", AttrValue::Str("https://x".into()))]);
        let text = a
            .text_with_marks("go", vec![Mark::new(link, attrs.clone())])
            .unwrap();
        let doc = a.branch("paragraph", Fragment::from_node(text)).unwrap();

        let rebound = doc.rebind(&b).unwrap();
        let mark = &rebound.child(0).marks()[0];
        assert_eq!(mark.typ, *b.mark_type("link").unwrap());
        assert_eq!(mark.attrs.get("href"), attrs.get("href"));
    }
}
