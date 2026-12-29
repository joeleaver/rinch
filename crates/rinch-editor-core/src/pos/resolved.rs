//! Resolving a [`Pos`] into a [`ResolvedPos`].
//!
//! A faithful port of ProseMirror's `Node.resolve` / `ResolvedPos`. Resolving a
//! position walks down the tree from the document root, recording at each depth
//! the node, the child index the position falls at, and the document position
//! just before that child. From that path we can answer all the geometric
//! questions the transform engine and selection need: the parent node, the offset
//! within it, and the positions before/after/inside any ancestor.

use std::borrow::Borrow;

use crate::EditorError;
use crate::model::{Mark, Node};
use crate::pos::Pos;

/// One level of the resolved path.
#[derive(Clone, Debug)]
struct PathEntry {
    /// The node at this depth.
    node: Node,
    /// The index, within this node's content, of the child the position falls at.
    index: usize,
    /// The document position immediately before that child (i.e. before
    /// `node`'s child #`index`). For an ancestor we descended through, this is the
    /// open-token position of the next deeper node.
    before: usize,
}

/// A position resolved against a document: its ancestor path, depth, and the
/// offset within the immediate parent node.
#[derive(Clone, Debug)]
pub struct ResolvedPos {
    pos: Pos,
    /// One entry per depth, `path[0]` = the document root.
    path: Vec<PathEntry>,
    depth: usize,
    /// Offset (in the parent's content position space) of the resolved position
    /// within its immediate parent — i.e. within a text node, the char offset.
    parent_offset: usize,
}

impl ResolvedPos {
    /// Resolve `pos` interpreting `doc` as the document root.
    pub(crate) fn resolve(doc: &Node, pos: Pos) -> Result<ResolvedPos, EditorError> {
        let target = pos.0;
        let content_size = doc.content_size();
        if target > content_size {
            return Err(EditorError::InvalidPosition(target, content_size));
        }

        let mut path: Vec<PathEntry> = Vec::new();
        let mut start = 0usize; // content-start of the current node
        let mut parent_offset = target;
        let mut node = doc.clone();

        loop {
            let (index, offset) = node.content().find_index(parent_offset);
            let rem = parent_offset - offset;
            path.push(PathEntry {
                node: node.clone(),
                index,
                before: start + offset,
            });
            if rem == 0 {
                break;
            }
            let child = node.child(index).clone();
            if child.is_text() {
                // The position is inside this text node; the immediate parent is
                // `node`, and `parent_offset` is the offset within its content.
                break;
            }
            parent_offset = rem - 1; // step past the child's open token
            start += offset + 1;
            node = child;
        }

        let depth = path.len() - 1;
        Ok(ResolvedPos {
            pos,
            path,
            depth,
            parent_offset,
        })
    }

    /// The resolved position.
    pub fn pos(&self) -> Pos {
        self.pos
    }

    /// The depth (0 = directly in the document root).
    pub fn depth(&self) -> usize {
        self.depth
    }

    /// The immediate parent node of the position.
    pub fn parent(&self) -> &Node {
        &self.path[self.depth].node
    }

    /// The ancestor node at `depth`.
    pub fn node(&self, depth: usize) -> &Node {
        &self.path[depth].node
    }

    /// The child index, within the node at `depth`, that the position falls at.
    pub fn index(&self, depth: usize) -> usize {
        self.path[depth].index
    }

    /// The child index *after* the position within the node at `depth`. Equal to
    /// [`Self::index`] except at the deepest level when the position sits inside a
    /// text node (then it is the next index). Port of `ResolvedPos.indexAfter`.
    pub fn index_after(&self, depth: usize) -> usize {
        self.index(depth)
            + if depth == self.depth && self.text_offset() == 0 {
                0
            } else {
                1
            }
    }

    /// The offset of the position within its immediate parent's content (within a
    /// text node, the char offset).
    pub fn parent_offset(&self) -> usize {
        self.parent_offset
    }

    /// The document position where the content of the node at `depth` begins.
    pub fn start(&self, depth: usize) -> usize {
        if depth == 0 {
            0
        } else {
            self.path[depth - 1].before + 1
        }
    }

    /// The document position where the content of the node at `depth` ends.
    pub fn end(&self, depth: usize) -> usize {
        self.start(depth) + self.node(depth).content_size()
    }

    /// The document position directly before the node at `depth` (its open
    /// token). `None` at depth 0 (the doc has no boundary token).
    pub fn before(&self, depth: usize) -> Option<usize> {
        if depth == 0 {
            None
        } else {
            Some(self.path[depth - 1].before)
        }
    }

    /// The document position directly after the node at `depth`. `None` at depth 0.
    pub fn after(&self, depth: usize) -> Option<usize> {
        self.before(depth).map(|b| b + self.node(depth).node_size())
    }

    /// The offset of the position within the deepest child boundary — i.e. the
    /// char offset into the text node the position sits in, or `0` at a non-text
    /// boundary. Port of `ResolvedPos.textOffset`.
    pub fn text_offset(&self) -> usize {
        self.pos.0 - self.path[self.depth].before
    }

    /// The node directly after the position within its parent, cut at the position
    /// if it falls inside a text node; `None` at the parent's end. Port of
    /// `ResolvedPos.nodeAfter`.
    pub fn node_after(&self) -> Option<Node> {
        let parent = self.parent();
        let index = self.index(self.depth);
        if index == parent.child_count() {
            return None;
        }
        let d_off = self.text_offset();
        let child = parent.child(index);
        if d_off > 0 {
            let to = if child.is_text() {
                child.text_len()
            } else {
                child.content_size()
            };
            Some(child.cut(d_off, to))
        } else {
            Some(child.clone())
        }
    }

    /// The node directly before the position within its parent, cut at the
    /// position if it falls inside a text node; `None` at the parent's start. Port
    /// of `ResolvedPos.nodeBefore`.
    pub fn node_before(&self) -> Option<Node> {
        let index = self.index(self.depth);
        let d_off = self.text_offset();
        if d_off > 0 {
            Some(self.parent().child(index).cut(0, d_off))
        } else if index == 0 {
            None
        } else {
            Some(self.parent().child(index - 1).clone())
        }
    }

    /// The deepest ancestor whose content range contains both this position and
    /// `pos` — the depth at which a slice between the two stays closed. Port of
    /// `ResolvedPos.sharedDepth`.
    pub fn shared_depth(&self, pos: Pos) -> usize {
        let p = pos.0;
        let mut depth = self.depth;
        while depth > 0 {
            if self.start(depth) <= p && self.end(depth) >= p {
                return depth;
            }
            depth -= 1;
        }
        0
    }

    /// The set of marks active *at* this position — the marks a character typed
    /// here would inherit. Port of `ResolvedPos.marks`, including the `inclusive`
    /// spec flag ([`MarkSpec::inclusive`](crate::MarkSpec::inclusive)):
    ///
    /// - **Inside** a text node: that node's own marks, inclusive or not.
    /// - **At a boundary** between two inline nodes: the marks of the node *before*
    ///   the position, minus every non-inclusive mark the node *after* does not carry
    ///   too. So a caret right after a link (a non-inclusive mark) reports no link,
    ///   while one right after bold text reports bold.
    /// - **At a link's start** mid-paragraph: the node before decides, as it does for
    ///   every mark, so the link is not reported there either.
    /// - **At the start** of a textblock (no node before): the marks of the node after,
    ///   minus every non-inclusive one (there is nothing before it to continue).
    ///
    /// **One deliberate departure from ProseMirror:** at a boundary where the node
    /// after carries a mark of the *same type* with different attrs — one link right
    /// against another — the node before's mark is kept, so text typed at the seam
    /// joins the first link. ProseMirror drops it (the text is plain). Plain text
    /// there cannot be projected onto the collaboration CRDT (yrs formatting
    /// markers) without writing a marker that brings a link back onto text nobody
    /// linked when a peer concurrently removes the second link (review of #901,
    /// round 2); text that continues the first link needs no marker at all.
    pub fn marks(&self) -> Vec<Mark> {
        let parent = self.parent();
        if parent.content().size() == 0 {
            return Vec::new();
        }
        if self.text_offset() > 0 {
            return parent.child(self.index(self.depth)).marks().to_vec();
        }
        let index = self.index(self.depth);
        let before = index
            .checked_sub(1)
            .and_then(|i| parent.content().maybe_child(i));
        let after = parent.content().maybe_child(index);
        let (main, other) = match before {
            Some(b) => (Some(b), after),
            None => (after, None),
        };
        let Some(main) = main else {
            return Vec::new();
        };
        main.marks()
            .iter()
            .filter(|m| {
                m.typ.spec().inclusive
                    || other.is_some_and(|o| {
                        let goes_on = |om: &Mark| {
                            om.typ == m.typ && (!m.typ.spec().may_repeat() || om.attrs == m.attrs)
                        };
                        o.marks().iter().any(goes_on)
                    })
            })
            .cloned()
            .collect()
    }

    /// The marks text typed over the selection from this position to `end` takes:
    /// those of the first inline node selected, minus every non-inclusive mark that
    /// does not go on past `end`. Port of `ResolvedPos.marksAcross`: a character
    /// typed over a bold word is bold, whatever stands before the word, and one
    /// typed over a whole link is not part of it.
    ///
    /// "Goes on" asks what [`marks`](Self::marks) asks at a seam: a mark of the same
    /// **type** after `end`, for the reason given there (ProseMirror asks for the same
    /// attrs too), and for a type that may repeat
    /// ([`MarkSpec::may_repeat`](crate::MarkSpec::may_repeat)) that very mark, so text
    /// typed over one comment right before another is in neither.
    ///
    /// `None` when no inline node starts the selection: the position is at its
    /// textblock's end, or outside any textblock. ProseMirror's callers type plain
    /// text then; [`Transaction::insert_text`](crate::Transaction::insert_text) takes
    /// [`marks`](Self::marks), as a caret there would.
    pub fn marks_across(&self, end: &ResolvedPos) -> Option<Vec<Mark>> {
        let Ok(marks) = self.marks_across_with(|| Ok::<_, std::convert::Infallible>(end));
        marks
    }

    /// [`marks_across`](Self::marks_across), asking for `end` only when a mark of
    /// the first node selected is not inclusive: inclusive ones are taken wherever
    /// the selection ends, and resolving a position in a table walks every row
    /// before it.
    pub(crate) fn marks_across_with<R: Borrow<ResolvedPos>, E>(
        &self,
        end: impl FnOnce() -> Result<R, E>,
    ) -> Result<Option<Vec<Mark>>, E> {
        let Some(first) = self
            .parent()
            .content()
            .maybe_child(self.index(self.depth))
            .filter(|n| n.is_inline())
        else {
            return Ok(None);
        };
        let marks = first.marks();
        if marks.iter().all(|m| m.typ.spec().inclusive) {
            return Ok(Some(marks.to_vec()));
        }
        let end = end()?;
        let end = end.borrow();
        let next = end.parent().content().maybe_child(end.index(end.depth));
        let goes_on = |m: &Mark| {
            next.is_some_and(|n| {
                n.marks().iter().any(|nm| {
                    nm.typ == m.typ && (!m.typ.spec().may_repeat() || nm.attrs == m.attrs)
                })
            })
        };
        Ok(Some(
            marks
                .iter()
                .filter(|m| m.typ.spec().inclusive || goes_on(m))
                .cloned()
                .collect(),
        ))
    }

    /// If the position is inside (or at the left edge of) a text node, return that
    /// node and the char offset within it; otherwise `None`.
    ///
    /// Seam rule: a position exactly between two adjacent text runs resolves to
    /// `Some(next_run, 0)` (the left edge of the following run); a position at the
    /// end of the last run, or at a non-text boundary, resolves to `None`. M2's
    /// cursor-mark and split logic relies on this defined rule.
    pub fn text_node(&self) -> Option<(&Node, usize)> {
        let parent = self.parent();
        let idx = self.index(self.depth);
        let child = parent.content().maybe_child(idx)?;
        if !child.is_text() {
            return None;
        }
        let start = self.start(self.depth);
        let before = self.path[self.depth].before;
        debug_assert!(before >= start, "text_node: content position underflow");
        let child_start_offset = before - start;
        Some((child, self.parent_offset - child_start_offset))
    }
}

#[cfg(test)]
mod tests {
    use crate::model::{Attrs, Fragment, Mark, Node};
    use crate::pos::Pos;
    use crate::{AttrValue, Schema};

    fn link(s: &Schema, href: &str) -> Mark {
        let attrs = Attrs::from_iter([("href", AttrValue::from(href.to_string()))]);
        Mark::new(s.mark_type("link").unwrap().clone(), attrs)
    }

    fn bold(s: &Schema) -> Mark {
        Mark::simple(s.mark_type("bold").unwrap().clone())
    }

    /// A one-paragraph doc from `(text, marks)` runs. The paragraph opens at 0, so
    /// its content starts at position 1.
    fn doc(s: &Schema, runs: Vec<(&str, Vec<Mark>)>) -> Node {
        let inline: Vec<Node> = runs
            .into_iter()
            .map(|(t, m)| s.text_with_marks(t, m).unwrap())
            .collect();
        let p = s
            .branch("paragraph", Fragment::from_children(inline))
            .unwrap();
        s.branch("doc", Fragment::from_node(p)).unwrap()
    }

    fn names(d: &Node, pos: usize) -> Vec<String> {
        d.resolve(Pos(pos))
            .unwrap()
            .marks()
            .iter()
            .map(|m| m.type_name().to_string())
            .collect()
    }

    // "see " 1..5, link "here" 5..9, " now" 9..13.
    fn linked(s: &Schema, m: Vec<Mark>) -> Node {
        doc(s, vec![("see ", vec![]), ("here", m), (" now", vec![])])
    }

    #[test]
    fn a_link_is_reported_inside_it_but_not_at_either_edge() {
        let s = Schema::starter_kit();
        let d = linked(&s, vec![link(&s, "https://a.example")]);
        assert!(
            names(&d, 5).is_empty(),
            "at its start the text before decides"
        );
        assert_eq!(names(&d, 6), ["link"], "inside");
        assert_eq!(names(&d, 8), ["link"], "before its last character");
        assert!(names(&d, 9).is_empty(), "right after its last character");
    }

    #[test]
    fn bold_stays_inclusive_at_its_end() {
        let s = Schema::starter_kit();
        let d = linked(&s, vec![bold(&s)]);
        assert!(
            names(&d, 5).is_empty(),
            "at its start the text before decides"
        );
        assert_eq!(names(&d, 9), ["bold"], "right after its last character");
    }

    #[test]
    fn at_a_link_end_the_inclusive_marks_on_it_are_kept() {
        let s = Schema::starter_kit();
        let d = linked(&s, vec![bold(&s), link(&s, "https://a.example")]);
        assert_eq!(names(&d, 9), ["bold"]);
    }

    #[test]
    fn a_link_that_goes_on_after_the_boundary_is_kept() {
        // The same link, with a bold part: the boundary between the two runs is
        // inside the link, not at its end.
        let s = Schema::starter_kit();
        let l = link(&s, "https://a.example");
        let d = doc(&s, vec![("ab", vec![l.clone()]), ("cd", vec![bold(&s), l])]);
        assert_eq!(names(&d, 3), ["link"]);
    }

    #[test]
    fn at_the_seam_of_two_different_links_the_first_goes_on() {
        // A departure from ProseMirror, which reports no link here: see `marks`.
        let s = Schema::starter_kit();
        let a = link(&s, "https://a.example");
        let d = doc(
            &s,
            vec![
                ("ab", vec![a.clone()]),
                ("cd", vec![link(&s, "https://b.example")]),
            ],
        );
        assert_eq!(d.resolve(Pos(3)).unwrap().marks(), vec![a]);
    }

    /// The starter kit with a `comment` mark that may repeat, and comments 1 and 2.
    fn two_comments() -> (Schema, Mark, Mark) {
        use crate::schema::{AttrSpec, MarkSpec};
        let spec = MarkSpec::builder("comment")
            .attr("id", AttrSpec::required())
            .inclusive(false)
            .build();
        let s = Schema::starter_kit_builder().mark("comment", spec).build();
        let comment = |id: &str| {
            let attrs = Attrs::from_iter([("id", crate::AttrValue::from(id))]);
            Mark::new(s.mark_type("comment").unwrap().clone(), attrs)
        };
        let (one, two) = (comment("1"), comment("2"));
        (s, one, two)
    }

    /// A mark that may repeat goes on only where that very mark does: at the seam of two
    /// comments, one ends.
    #[test]
    fn at_the_seam_of_two_comments_the_first_ends() {
        let (s, one, two) = two_comments();
        let both = vec![one.clone(), two.clone()];
        let d = doc(&s, vec![("ab", vec![one]), ("cd", both), ("ef", vec![two])]);
        let ids = |pos: usize| -> Vec<String> {
            let marks = d.resolve(Pos(pos)).unwrap().marks();
            let id = |m: &Mark| m.attrs.get_str("id").unwrap().to_string();
            marks.iter().map(id).collect()
        };
        assert_eq!(ids(3), ["1"], "1 goes on, 2 has not begun");
        assert_eq!(ids(5), ["2"], "1 ends");
        assert!(ids(7).is_empty());
    }

    #[test]
    fn at_a_textblock_edge_a_link_is_not_reported() {
        let s = Schema::starter_kit();
        let d = doc(
            &s,
            vec![("here", vec![bold(&s), link(&s, "https://a.example")])],
        );
        assert_eq!(
            names(&d, 1),
            ["bold"],
            "at the start: the node after, minus the link"
        );
        assert_eq!(
            names(&d, 5),
            ["bold"],
            "at the end: the node before, minus the link"
        );
    }

    /// The marks typed text takes over `from..to`.
    fn across(d: &Node, from: usize, to: usize) -> Option<Vec<Mark>> {
        let end = d.resolve(Pos(to)).unwrap();
        d.resolve(Pos(from)).unwrap().marks_across(&end)
    }

    #[test]
    fn text_typed_over_a_selection_takes_the_marks_it_replaces() {
        let s = Schema::starter_kit();
        // "an " 1..4, bold "old" 4..7, " one" 7..11.
        let b = vec![bold(&s)];
        let d = doc(
            &s,
            vec![("an ", vec![]), ("old", b.clone()), (" one", vec![])],
        );
        assert_eq!(across(&d, 4, 7), Some(b.clone()), "the bold word");
        assert_eq!(across(&d, 4, 9), Some(b), "from it, on into plain text");
        assert_eq!(across(&d, 2, 7), Some(vec![]), "from plain text into it");
        assert_eq!(across(&d, 11, 11), None, "nothing after the start");
    }

    #[test]
    fn text_typed_over_a_link_is_in_it_only_if_the_link_goes_on() {
        let s = Schema::starter_kit();
        let a = link(&s, "a");
        let d = linked(&s, vec![a.clone()]);
        assert_eq!(across(&d, 5, 9), Some(vec![]), "the whole link");
        assert_eq!(across(&d, 5, 7), Some(vec![a.clone()]), "its first half");
        assert_eq!(across(&d, 7, 9), Some(vec![]), "its second half");
        assert_eq!(across(&d, 6, 8), Some(vec![a.clone()]), "its middle");
        // Right against another link, as `marks` at that seam.
        let two = vec![("one", vec![a.clone()]), ("two", vec![link(&s, "b")])];
        assert_eq!(across(&doc(&s, two), 1, 4), Some(vec![a]));
    }

    /// As `marks` at that seam: another comment after the text is not this one going on.
    #[test]
    fn text_typed_over_a_comment_right_before_another_is_in_neither() {
        let (s, one, two) = two_comments();
        let d = doc(&s, vec![("ab", vec![one.clone()]), ("cd", vec![two])]);
        assert_eq!(across(&d, 1, 3), Some(vec![]), "the whole of comment 1");
        assert_eq!(across(&d, 1, 2), Some(vec![one]), "its first half");
    }
}
