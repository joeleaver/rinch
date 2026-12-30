//! Which element each edge box ([`EDGE_BOX`]) is an edge of, and what that element holds: where
//! parley puts it on a line of mixed directions (#3870).

use super::*;

/// The elements of an IFC with edge boxes, as the walk meets them.
#[derive(Default)]
pub(crate) struct InlineEdgeList {
    /// In document order, their text in [`IfcText::len`]'s terms.
    elements: Vec<parley::InlineEdges>,
    /// The inline boxes pushed so far, of every kind. A box's own number
    /// holds: one is inserted before a trailing forced break
    /// ([`IfcText::push_edge_box`]), never before another box.
    boxes: usize,
}

impl InlineEdgeList {
    /// An inline box is about to be pushed.
    pub(super) fn count_box(&mut self) {
        self.boxes += 1;
    }
}

impl IfcText<'_> {
    /// An element that has an edge box (#1426) starts: `ltr` by its own
    /// `direction`, which says which side its start edge is, and
    /// `keeps_spaces` by its `white-space`. Its edges are drawn around what it
    /// holds on each line, whatever the direction of that
    /// ([`parley::InlineEdges`], #3870). The answer is for
    /// [`Self::note_edge`] and [`Self::close_edges`].
    pub(crate) fn open_edges(&mut self, ltr: bool, keeps_spaces: bool) -> (usize, bool) {
        let (len, boxes) = (self.len, self.edges.boxes);
        self.edges.elements.push(parley::InlineEdges {
            text: len..len,
            boxes: boxes..boxes,
            is_rtl: !ltr,
            left: None,
            right: None,
            keeps_trailing_spaces: keeps_spaces || self.preserve_all,
        });
        (self.edges.elements.len() - 1, ltr)
    }

    /// The next box pushed is the start edge, or the `end` one, of the
    /// element `edges` stands for.
    pub(crate) fn note_edge(&mut self, edges: Option<(usize, bool)>, end: bool) {
        let Some((element, ltr)) = edges else { return };
        let next = Some(self.edges.boxes);
        let element = &mut self.edges.elements[element];
        if ltr != end {
            element.left = next;
        } else {
            element.right = next;
        }
    }

    /// The element `edges` stands for ends: all it holds is pushed.
    pub(crate) fn close_edges(&mut self, (element, _): (usize, bool)) {
        let element = &mut self.edges.elements[element];
        element.text.end = self.len;
        element.boxes.end = self.edges.boxes;
    }

    /// The elements with edge boxes, their text in the final text (after
    /// [`Self::finish`]).
    pub(crate) fn inline_edges(&self) -> Vec<parley::InlineEdges> {
        self.edges
            .elements
            .iter()
            .map(|e| parley::InlineEdges {
                text: self.remap(e.text.start)..self.remap(e.text.end),
                ..e.clone()
            })
            .collect()
    }
}
