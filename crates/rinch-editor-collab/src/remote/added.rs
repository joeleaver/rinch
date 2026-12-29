//! Whether a peer's update put anything into a range that is to stay a selection.

use std::ops::Range;

use rinch_editor_core::Node;

use super::atoms::{AtomIds, InlineIds, block_atoms, inline_atoms, is_block_atom, is_inline_atom};
use super::block_diff::BlockDiff;
use super::held::HeldEnds;
use crate::projection::BlockId;

/// The two documents around an update, and what tells their atoms apart.
pub(super) struct Update<'a> {
    pub(super) old: &'a Node,
    pub(super) target: &'a Node,
    pub(super) diff: &'a BlockDiff,
    pub(super) ids: Option<&'a AtomIds<'a>>,
    pub(super) held: Option<&'a HeldEnds>,
}

/// Whether the range `is` of the converged document holds anything the range `was` of the
/// old one did not, so that typing over it would delete what was never selected.
///
/// Both ranges are read as a list of [`Piece`]s, and what `is` holds must be what `was`
/// held, in the same order, less what is gone: the same characters and atoms with the same
/// marks and attributes, in blocks of the same types and attributes. A split and a join of
/// like blocks add nothing, nor does a delete that leaves no empty block. **Any doubt is a
/// yes**: a selection lost costs less than a peer's work. Letters are told by what they are,
/// not by who typed them.
///
/// With `one_paragraph`, one paragraph is all that changed: the text a peer types there is
/// part of what the ends hold, however it is marked, and only its inline atoms count.
///
/// Reads what the update changed, not the whole selection, where both ends allow.
pub(super) fn adds(
    update: &Update,
    was: Range<usize>,
    is: Range<usize>,
    one_paragraph: bool,
) -> bool {
    let none = update.ids.is_some_and(|ids| ids.none);
    if one_paragraph && none {
        return false;
    }
    let (from, to) = update.changed_part(&was, &is);
    let inline = update
        .ids
        .and_then(|ids| ids.inline_fitting(update.old, update.target));
    let had = Content::read(
        update.old,
        &was,
        from,
        Ids::new(none, update.ids.map(|ids| ids.old), inline.map(|i| i.old)),
    );
    let has = Content::read(
        update.target,
        &is,
        to,
        Ids::new(none, update.ids.map(|ids| ids.new), inline.map(|i| i.new)),
    );
    // Whether two pieces stand in like blocks, remembered for the run they are in.
    let mut places = None;
    let mut like_place = |a: usize, b: usize| match places {
        Some((x, y, like)) if (x, y) == (a, b) => like,
        _ => {
            let (a_in, b_in) = (&had.places[a], &has.places[b]);
            let like =
                a_in.len() == b_in.len() && a_in.iter().zip(b_in).all(|(a, b)| same_markup(a, b));
            places = Some((a, b, like));
            like
        }
    };
    let counts = |piece: &&Piece| !one_paragraph || matches!(piece.what, What::Inline(_));
    let mut left = had.pieces.iter().filter(counts);
    !has.pieces.iter().filter(counts).all(|new| {
        left.any(|old| {
            update.same(old, new, inline) && (one_paragraph || like_place(old.place, new.place))
        })
    })
}

impl Update<'_> {
    /// The parts of the two ranges to compare. An end that is outside the changed blocks,
    /// at one place on both sides, has nothing but equal blocks between it and them.
    fn changed_part(&self, was: &Range<usize>, is: &Range<usize>) -> (Range<usize>, Range<usize>) {
        let (mut from, mut to) = (was.clone(), is.clone());
        let (old_size, new_size) = (self.old.content_size(), self.target.content_size());
        if was.start == is.start && was.start <= self.diff.start {
            (from.start, to.start) = (self.diff.start, self.diff.start);
        }
        if was.end >= self.diff.end && old_size - was.end == new_size - is.end {
            (from.end, to.end) = (self.diff.end, new_size - (old_size - self.diff.end));
        }
        (from, to)
    }

    /// Whether `new` is `old`, wherever the two stand.
    fn same(&self, old: &Piece, new: &Piece, inline: Option<InlineIds>) -> bool {
        let same_atom = match (&old.what, &new.what) {
            (What::Char(a), What::Char(b)) => {
                return a == b && old.node.marks() == new.node.marks();
            }
            // A block with nothing in it is all there is of itself.
            (What::Empty, What::Empty) => true,
            (What::Block(Some(a)), What::Block(Some(b))) => a == b,
            (What::Inline(Some(a)), What::Inline(Some(b))) => a == b,
            // One this editor made since the last read is not known by its id. It was in the
            // CRDT before the update, and is none of those that are known.
            (What::Inline(None), What::Inline(Some(new))) => {
                self.held.is_some_and(|held| held.had(new))
                    && inline.is_some_and(|i| i.old.iter().all(|id| id.as_deref() != Some(*new)))
            }
            (What::Block(_), What::Block(_)) | (What::Inline(_), What::Inline(_)) => {
                old.node.same_ref(new.node)
            }
            _ => false,
        };
        same_atom && same_markup(old.node, new.node) && old.node.marks() == new.node.marks()
    }
}

fn same_markup(a: &Node, b: &Node) -> bool {
    a.type_name() == b.type_name() && a.attrs() == b.attrs()
}

/// One thing a range holds that holds nothing itself.
struct Piece<'a> {
    what: What<'a>,
    /// The node it is, or the text node it is in.
    node: &'a Node,
    /// The blocks it stands in: an index of [`Content::places`].
    place: usize,
}

enum What<'a> {
    Char(char),
    /// A leaf block atom (an embed, a rule) with its CRDT block, if known.
    Block(Option<BlockId>),
    /// An inline atom (an image, a hard break) with its identity, if known.
    Inline(Option<&'a str>),
    /// A block without content: an empty paragraph, also as all there is in a table cell
    /// or a list item.
    Empty,
}

/// The ids of a document's atoms, and how many atoms have been passed.
struct Ids<'a> {
    /// The document holds no atom: nothing is counted.
    none: bool,
    blocks: Option<&'a [BlockId]>,
    inline: Option<&'a [Option<String>]>,
    passed: (usize, usize),
}

impl<'a> Ids<'a> {
    fn new(
        none: bool,
        blocks: Option<&'a [BlockId]>,
        inline: Option<&'a [Option<String>]>,
    ) -> Ids<'a> {
        Ids {
            none,
            blocks,
            inline,
            passed: (0, 0),
        }
    }

    fn pass(&mut self, node: &Node) {
        if !self.none {
            self.passed.0 += block_atoms(node);
            self.passed.1 += inline_atoms(node);
        }
    }
}

/// What a range of a document holds.
struct Content<'a> {
    pieces: Vec<Piece<'a>>,
    /// The blocks around a piece, from the outside in. One that holds the whole range is
    /// not among them, for it is not in the range, except the textblock.
    places: Vec<Vec<&'a Node>>,
}

impl<'a> Content<'a> {
    /// The pieces in `part` of `doc`, which is what is to be read of the range `whole`.
    fn read(doc: &'a Node, whole: &Range<usize>, part: Range<usize>, mut ids: Ids<'a>) -> Self {
        let mut content = Content {
            pieces: Vec::new(),
            places: Vec::new(),
        };
        content.walk(doc, 0, &mut Vec::new(), whole, &part, &mut ids);
        content
    }

    /// The children of `parent`, whose content starts at `at`; `around` is their place.
    fn walk(
        &mut self,
        parent: &'a Node,
        mut at: usize,
        around: &mut Vec<&'a Node>,
        whole: &Range<usize>,
        part: &Range<usize>,
        ids: &mut Ids<'a>,
    ) {
        let place = self.places.len();
        self.places.push(around.clone());
        for node in parent.content().children() {
            let (start, end) = (at, at + node.node_size());
            at = end;
            if start >= part.end {
                return;
            }
            if end <= part.start {
                ids.pass(node);
                continue;
            }
            let what = if let Some(text) = node.text() {
                let from = part.start.saturating_sub(start);
                let len = part.end.min(end) - start - from;
                let held = text.chars().skip(from).take(len);
                self.pieces.extend(held.map(|c| Piece {
                    what: What::Char(c),
                    node,
                    place,
                }));
                continue;
            } else if is_inline_atom(node) {
                let id = ids
                    .inline
                    .and_then(|known| known.get(ids.passed.1)?.as_deref());
                What::Inline(id)
            } else if is_block_atom(node) {
                What::Block(
                    ids.blocks
                        .and_then(|known| known.get(ids.passed.0).copied()),
                )
            } else if node.child_count() == 0 {
                What::Empty
            } else {
                let holds_all = start < whole.start && end > whole.end;
                let is_around = node.is_textblock() || !holds_all;
                if is_around {
                    around.push(node);
                }
                self.walk(node, start + 1, around, whole, part, ids);
                if is_around {
                    around.pop();
                }
                continue;
            };
            ids.pass(node);
            self.pieces.push(Piece { what, node, place });
        }
    }
}
