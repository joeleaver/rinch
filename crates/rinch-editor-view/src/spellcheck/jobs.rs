//! What a check covers: the textblocks' dirty words, checked whole or, on the
//! web, in pieces.

use std::ops::Range;

use rinch_editor_core::Node;
use rinch_spell::runtime as spell;

use super::{BlockJob, Skip, Slicer};

/// The dirty words of `doc`: every textblock a dirty range reaches, with the
/// dirty part of its text widened to white space.
pub(crate) fn jobs(
    doc: &Node,
    dirty: &[(usize, usize)],
    skip: &Skip,
    block_off: &dyn Fn(usize) -> bool,
) -> Vec<BlockJob> {
    dirty_blocks(doc, dirty, skip)
        .into_iter()
        .filter(|(pos, _)| !block_off(*pos))
        .filter_map(|(pos, block)| block_job(pos, &block, dirty, skip))
        .collect()
}

/// Every textblock of `doc` a dirty range reaches (not inside a skipped
/// node), with its position, in document order.
pub(super) fn dirty_blocks(
    doc: &Node,
    dirty: &[(usize, usize)],
    skip: &Skip,
) -> Vec<(usize, Node)> {
    let mut blocks: Vec<(usize, Node)> = Vec::new();
    for &(a, b) in dirty {
        let (a, b) = (a.min(doc.content_size()), b.min(doc.content_size()));
        doc.nodes_between(
            a,
            b.max(a + 1).min(doc.content_size()),
            &mut |node, pos, _| {
                if skip.nodes.iter().any(|t| t == node.type_name()) {
                    return false;
                }
                if node.is_textblock() {
                    // `dirty` is sorted and the walk is in document order, so
                    // a block already taken is the last one taken.
                    if blocks.last().is_none_or(|(p, _)| *p < pos) {
                        blocks.push((pos, node.clone()));
                    }
                    false
                } else {
                    true
                }
            },
        );
    }
    blocks
}

/// The check of the textblock `block` at `pos`: its text, and the dirty part
/// of it widened to white space. `None` when nothing in it is dirty.
fn block_job(pos: usize, block: &Node, dirty: &[(usize, usize)], skip: &Skip) -> Option<BlockJob> {
    let start = pos + 1;
    let mut text = String::new();
    // Text under a skipped mark is U+FFFC, one per position, so it is
    // never a word and the positions stay aligned.
    for i in 0..block.child_count() {
        let child = block.child(i);
        let skipped = child
            .marks()
            .iter()
            .any(|m| skip.marks.iter().any(|n| n == m.type_name()));
        match child.text() {
            Some(t) if !skipped => text.push_str(t),
            _ => (0..child.node_size()).for_each(|_| text.push('\u{FFFC}')),
        }
    }
    let chars = text.chars().count();
    let byte_of = |c: usize| text.char_indices().nth(c).map_or(text.len(), |(i, _)| i);
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for &(a, b) in dirty {
        let (a, b) = (a.max(start), b.min(start + chars));
        if a > b {
            continue;
        }
        let r = spell::widen_to_tokens(&text, byte_of(a - start)..byte_of(b - start));
        spell::add_range(&mut ranges, r);
    }
    (!ranges.is_empty()).then_some(BlockJob {
        start,
        text,
        ranges,
    })
}

/// The document ranges a check covered, and the misspelled words in them.
pub(crate) type CheckResult = (Vec<(usize, usize)>, Vec<(usize, usize)>);

/// Check `jobs` (on the checking thread): the document ranges checked, and
/// the misspelled words found in them.
pub(crate) fn run_jobs(session: &spell::Session, jobs: &[BlockJob]) -> CheckResult {
    let mut checked = Vec::new();
    let mut found = Vec::new();
    for job in jobs {
        let pos = |byte: usize| job.start + job.text[..byte].chars().count();
        checked.extend(job.ranges.iter().map(|r| (pos(r.start), pos(r.end))));
        found.extend(
            session
                .check_ranges(&job.text, &job.ranges)
                .into_iter()
                .map(|r| (pos(r.start), pos(r.end))),
        );
    }
    (checked, found)
}
impl Slicer {
    /// The next piece to check, moving on to the next block (skipping the
    /// ones `block_off` turns off) when this one is done.
    pub(super) fn next_piece(&mut self, block_off: &dyn Fn(usize) -> bool) -> Option<Range<usize>> {
        loop {
            if let Some((_, pieces, _)) = &mut self.current
                && let Some(piece) = pieces.pop_front()
            {
                return Some(piece);
            }
            let (pos, block) = self.blocks.get(self.next)?.clone();
            self.next += 1;
            if block_off(pos) {
                continue;
            }
            self.current = block_job(pos, &block, &self.dirty, &self.skip).map(|job| {
                let pieces = job
                    .ranges
                    .iter()
                    .flat_map(|r| pieces(&job.text, r.clone(), self.chunk_bytes))
                    .collect();
                (job, pieces, (0, 0))
            });
        }
    }

    /// The document position of byte `byte` of the current block's text,
    /// counting on from the last one asked (bytes are asked in order).
    pub(super) fn pos(&mut self, byte: usize) -> usize {
        let (job, _, (b, c)) = self.current.as_mut().expect("a block is being checked");
        *c += job.text[*b..byte].chars().count();
        *b = byte;
        job.start + *c
    }
}

/// `range` of `text` cut at white space into pieces of about `chunk`
/// bytes.
fn pieces(text: &str, range: Range<usize>, chunk: usize) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = range.start;
    while start < range.end {
        let mut end = (start + chunk.max(1)).min(range.end);
        while !text.is_char_boundary(end) {
            end += 1;
        }
        if end < range.end {
            end = text[end..range.end]
                .find(char::is_whitespace)
                .map_or(range.end, |i| end + i);
        }
        out.push(start..end);
        start = end;
    }
    out
}
