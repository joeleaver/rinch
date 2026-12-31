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
    /// How many elements with edges are open.
    open: usize,
    /// How many inline elements are open, and how few were at once since the
    /// last content.
    depth: usize,
    least: usize,
    /// The text and atomic inlines pushed when an element last started or
    /// ended, and the inline boxes then.
    content: (usize, usize),
    boxes_at_content: usize,
    /// How many atomic inlines were pushed.
    pub(super) atomics: usize,
    /// See [`IfcText::trailing_edges`].
    trailing: Vec<std::ops::Range<usize>>,
}

impl InlineEdgeList {
    /// An inline box is about to be pushed.
    pub(super) fn count_box(&mut self) {
        self.boxes += 1;
    }

    /// An inline element starts or ends, `len` bytes of text in.
    fn note_content(&mut self, len: usize) {
        let content = (len, self.atomics);
        if self.content != content {
            self.content = content;
            self.least = self.depth;
            self.boxes_at_content = self.boxes;
        }
    }

    /// An inline element starts, `len` bytes of text in.
    pub(super) fn open_element(&mut self, len: usize) {
        self.note_content(len);
        self.depth += 1;
    }

    /// An inline element ends, `len` bytes of text in.
    pub(super) fn close_element(&mut self, len: usize) {
        self.note_content(len);
        self.depth = self.depth.saturating_sub(1);
        if self.depth <= self.least {
            self.least = self.depth;
            // Every element started since the content has ended.
            if self.boxes > self.boxes_at_content {
                let from = self.boxes_at_content;
                match self.trailing.last_mut() {
                    Some(last) if last.start == from => last.end = self.boxes,
                    _ => self.trailing.push(from..self.boxes),
                }
            }
        }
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
        self.edges.open += 1;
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
        self.edges.open -= 1;
        let element = &mut self.edges.elements[element];
        element.text.end = self.len;
        element.boxes.end = self.edges.boxes;
    }

    /// Whether an element that has an edge box is open.
    pub(crate) fn is_inside_edges(&self) -> bool {
        self.edges.open > 0
    }

    /// The inline boxes (by number, ascending), after some content's, up to
    /// the last at which no element that started since that content is open:
    /// the empty elements among them stay with it at a soft wrap (#3983). Chrome
    /// 159 keeps the padded `<i></i>` of `two <i></i>next` on the line of
    /// `two`, though it overflow it, and takes that of `two <a><i></i>next</a>`
    /// to the next line with the `<a>` it is in.
    pub(crate) fn trailing_edges(&mut self) -> Vec<std::ops::Range<usize>> {
        std::mem::take(&mut self.edges.trailing)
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
