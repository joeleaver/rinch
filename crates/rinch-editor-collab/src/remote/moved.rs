//! Where the text around a selection's end was moved to, in a CRDT that has no move.
//!
//! A split, a join and a block that changed kind delete text in one place and write it
//! again in another (`gap_of_least_moved_text`, #1850). What says so afterwards is two
//! runs of text: the one **deleted** around the end, and the one **inserted** around some
//! place. If they are the same text, that text was moved, and the end goes with it. A few
//! equal characters say nothing: " the" is in most sentences.
//!
//! Two runs that are the same from end to end are a move wherever they are. The peer may
//! have typed at the moved piece or in it too, so less will do ([`was_moved`]), but only
//! where the update shows something that moves text:
//!
//! * The place is in a block the update inserted, or the end's own block is gone: what a
//!   split, a join or a retype leaves. The match reaches an end of both runs, or most of
//!   the two runs is the same text.
//! * The place is in the end's own block, split and joined again: most of the two runs is
//!   the same text, and it is not a short one.
//!
//! From a block that is still there into another that was there before, only the first rule
//! holds.
//!
//! Where the evidence is weaker the end stays where the text rule or the CRDT puts it: a
//! caret that did not follow its text is a smaller fault than one in a stranger's paragraph.

use std::cmp::Reverse;
use std::ops::Range;

use yrs::branch::{Branch, BranchID};
use yrs::{Assoc, ID, IndexedSequence, StateVector, Transact};

use rinch_editor_core::{Node, Pos};

use super::carry::flat_units;
use super::held::{CONTEXT, HeldEnd};
use crate::projection::{CollabDoc, model_view, u16_offset};

/// A match shorter than this counts only when it is the whole of what was inserted there.
const ENOUGH: usize = 4;

/// Half of what is held on one side of an end: text enough to be known by itself.
const HALF_A_SIDE: usize = CONTEXT / 2;

/// Shorter runs than this, past an edit in a moved piece, are not counted as its text.
const SHORTEST_RUN: usize = 3;

/// How many places that read like an end's are looked up in the CRDT.
const MOST_LOOKUPS: usize = 32;

/// How far from a place a run is followed.
const REACH: usize = 2 * CONTEXT;

/// Text on the two sides of a place, before it and after it, each read away from it.
type Sides = [Vec<char>; 2];

fn sides(units: &[char], at: usize) -> Sides {
    let (left, right) = units.split_at(at);
    [left.iter().rev().copied().collect(), right.to_vec()]
}

/// The text deleted around an end: what was `held` for it, less what is still around
/// `source`, where the end's block has its place now (`None`: the block is gone, and all
/// of it with it).
fn deleted_around(held: &HeldEnd, target: &Node, source: Option<usize>) -> Sides {
    let mut deleted = [
        held.before.iter().rev().copied().collect::<Vec<_>>(),
        held.after.clone(),
    ];
    let now = source
        .and_then(|pos| target.resolve(Pos(pos)).ok())
        .and_then(|at| Some(sides(&flat_units(at.parent())?, at.parent_offset())));
    if let Some(now) = now {
        // The end's own character is known to be gone, whatever stands there now.
        let own = [held.after_its_char, !held.after_its_char];
        for side in 0..2 {
            let gone = nearest_gone(&deleted[side], &now[side], usize::from(own[side]));
            deleted[side].truncate(gone);
        }
    }
    deleted
}

/// How many characters of `held`, one side of an end, are gone from `now`, the same side
/// of its place: those up to where the rest of `held` goes on in `now`. That is right at
/// the place; or a little on, if the peer typed there: all of the rest, or, of a longer
/// one ([`HALF_A_SIDE`]), at least half, its far part having changed. At least `least`.
fn nearest_gone(held: &[char], now: &[char], least: usize) -> usize {
    let still_there = |gone: usize| {
        let rest = &held[gone..];
        let on_from = |skipped: usize| shared(rest.iter().zip(&now[skipped..]));
        let there = on_from(0);
        if there == rest.len() {
            return Some(there);
        }
        let further = (1..=now.len().min(REACH)).map(on_from);
        let kept = further.fold(there, usize::max);
        let whole = kept == rest.len() && kept >= ENOUGH;
        (whole || (kept >= HALF_A_SIDE && 2 * kept >= rest.len())).then_some(kept)
    };
    (least.min(held.len())..=held.len())
        .filter_map(|gone| Some((still_there(gone)?, Reverse(gone))))
        .max()
        .map_or(held.len(), |(_, Reverse(gone))| gone)
}

/// Somewhere in the new document that reads like the place an end was at.
struct Place {
    pos: usize,
    /// How much of the text before and after it is the text that was deleted.
    matched: [usize; 2],
}

/// The run of characters the update inserted around a place.
struct Inserted {
    range: Range<usize>,
    /// Whether it is the text of a block the update inserted.
    new_block: bool,
    /// The run itself, on the two sides of the place.
    text: Sides,
}

/// What became of an end's own block, asked about some place.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Gone,
    /// The place is in it.
    Here,
    Elsewhere,
}

/// Where the text around `held` was moved to, the character it was at being deleted: the
/// place in the `changed` top-level blocks of `target` with the most of that text on both
/// sides, the nearest to `near` among equals, that the text was moved to by the rule above.
/// `source` is where the end's own block has its place now, if that block is still there.
/// `None` when there is none: the text was deleted, not moved.
pub(super) fn moved_to(
    held: &HeldEnd,
    seen: &StateVector,
    cdoc: &CollabDoc,
    target: &Node,
    changed: Range<usize>,
    source: Option<usize>,
    near: usize,
) -> Option<usize> {
    let deleted = deleted_around(held, target, source);
    // The content of the end's own block.
    let own = source
        .and_then(|pos| target.resolve(Pos(pos)).ok())
        .map(|at| at.start(at.depth())..=at.end(at.depth()));
    let mut places = Vec::new();
    let mut start = 0;
    for index in 0..changed.end.min(target.child_count()) {
        let block = target.child(index);
        if index >= changed.start {
            places_in(&deleted, block, start, &mut places);
        }
        start += block.node_size();
    }
    places.sort_by_key(|p| (Reverse(p.matched[0] + p.matched[1]), p.pos.abs_diff(near)));
    places
        .into_iter()
        .take(MOST_LOOKUPS)
        .find(|place| {
            // The character it was at, if it is there.
            let beside = match held.after_its_char {
                true if place.matched[0] > 0 => place.pos - 1,
                false if place.matched[1] == 0 => place.pos - 1,
                _ => place.pos,
            };
            let source = match &own {
                None => Source::Gone,
                Some(own) if own.contains(&place.pos) => Source::Here,
                Some(_) => Source::Elsewhere,
            };
            inserted_around(cdoc, seen, target, place.pos).is_some_and(|run| {
                run.range.contains(&beside) && was_moved(&deleted, place, &run, source)
            })
        })
        .map(|place| place.pos)
}

/// Whether the text `deleted` around an end was moved to `place`, in the inserted `run`.
/// `source` is what became of the end's own block.
fn was_moved(deleted: &Sides, place: &Place, run: &Inserted, source: Source) -> bool {
    let both = |sides: [bool; 2]| sides == [true; 2];
    let one = |sides: [bool; 2]| sides != [false; 2];
    // Whether the match goes on, on each side, to the end of the run that was deleted and
    // to the end of the one that was inserted.
    let all_deleted = [0, 1].map(|side| place.matched[side] == deleted[side].len());
    let all_inserted = [0, 1].map(|side| place.matched[side] >= run.text[side].len());
    if both(all_deleted) && both(all_inserted) {
        return true;
    }
    let (block_gone, own_block) = (source == Source::Gone, source == Source::Here);
    if !run.new_block && !block_gone && !own_block {
        return false;
    }
    // How much of the two runs is the same text: right at the place, and in all.
    let (mut matched, mut common) = (0, 0);
    let (mut old_len, mut new_len) = (0, 0);
    for ((old, new), here) in deleted.iter().zip(&run.text).zip(place.matched) {
        let here = here.min(new.len());
        matched += here;
        common += here + common_runs(&old[here..], &new[here..]);
        old_len += old.len();
        new_len += new.len().min(CONTEXT);
    }
    // A piece the peer edited as well: most of the two runs is the same text.
    let mostly_the_same = common >= ENOUGH && 2 * common >= old_len.max(new_len);
    if own_block {
        // Split and joined again. Little is lost by staying, so little text is no reason
        // to go.
        return mostly_the_same && common >= HALF_A_SIDE;
    }
    // Nothing was inserted but one end of what was deleted.
    if both(all_inserted) && one(all_deleted) {
        return true;
    }
    if mostly_the_same {
        return true;
    }
    if matched < ENOUGH {
        return false;
    }
    // The whole of a block that is gone, or a long text, in the middle of other new text.
    if both(all_deleted) && (block_gone || matched >= CONTEXT) {
        return true;
    }
    // A piece with something typed at one end of it.
    let to_an_end = [0, 1].map(|side| all_deleted[side] || all_inserted[side]);
    if both(to_an_end) && one(all_deleted) && one(all_inserted) {
        return true;
    }
    // One end of both runs, and nearly all that was deleted.
    let at_a_corner = (0..2).any(|side| all_deleted[side] && all_inserted[side]);
    at_a_corner && 4 * common >= 3 * old_len
}

/// How much of `a` and `b` is the same text in the same order, in runs of at least
/// [`SHORTEST_RUN`] characters.
fn common_runs(a: &[char], b: &[char]) -> usize {
    // `best[i][j]` is the answer for `a[i..]` and `b[j..]`, `run[i][j]` how much they
    // share at their start.
    let mut best = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    let mut run = best.clone();
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            if a[i] == b[j] {
                run[i][j] = run[i + 1][j + 1] + 1;
            }
            best[i][j] = (SHORTEST_RUN..=run[i][j])
                .map(|n| n + best[i + n][j + n])
                .fold(best[i + 1][j].max(best[i][j + 1]), usize::max);
        }
    }
    best[0][0]
}

/// The run the update inserted (what is not in `seen`) around `pos` of `target`, looked at
/// no further than [`REACH`] from it.
fn inserted_around(
    cdoc: &CollabDoc,
    seen: &StateVector,
    target: &Node,
    pos: usize,
) -> Option<Inserted> {
    let at = target.resolve(Pos(pos)).ok()?;
    let units = flat_units(at.parent())?;
    let is_new = |id: &ID| id.clock >= seen.get(&id.client);
    let txn = cdoc.doc.transact();
    let (text, _) = cdoc.stored_text(&txn, &at, false)?;
    let offset = at.parent_offset();
    let new_block =
        matches!(AsRef::<Branch>::as_ref(&text).id(), BranchID::Nested(id) if is_new(&id));
    let (before, after) = (
        offset.saturating_sub(REACH)..offset,
        offset..units.len().min(offset + REACH),
    );
    let (before, after) = if new_block {
        (before.len(), after.len())
    } else {
        let (stored, view) = model_view(&txn, &text, at.parent())?;
        let inserted = |k: &usize| {
            let at = u16_offset(&stored, view.stored_at(*k));
            text.sticky_index(&txn, at, Assoc::After)
                .is_some_and(|sticky| sticky.id().is_some_and(is_new))
        };
        (
            before.rev().take_while(inserted).count(),
            after.take_while(inserted).count(),
        )
    };
    Some(Inserted {
        range: pos - before..pos + after,
        new_block,
        text: sides(&units[offset - before..offset + after], before),
    })
}

/// How many of `pairs` are equal before the first that is not.
fn shared<'a>(pairs: impl Iterator<Item = (&'a char, &'a char)>) -> usize {
    pairs.take_while(|(x, y)| x == y).count()
}

/// The places in `node`, which starts at `start`, where some of the `deleted` text is. A
/// short match is one only where it is all of that text, or at an end of its block.
fn places_in(deleted: &Sides, node: &Node, start: usize, out: &mut Vec<Place>) {
    if !node.is_textblock() {
        let mut at = start + 1;
        for i in 0..node.child_count() {
            places_in(deleted, node.child(i), at, out);
            at += node.child(i).node_size();
        }
        return;
    }
    let Some(units) = flat_units(node) else {
        return;
    };
    let [before, after] = deleted;
    for at in 0..=units.len() {
        let (left, right) = units.split_at(at);
        let matched = [
            shared(before.iter().zip(left.iter().rev())),
            shared(after.iter().zip(right)),
        ];
        let all = matched == [before.len(), after.len()];
        let at_an_edge = matched[0] == left.len() || matched[1] == right.len();
        let total = matched[0] + matched[1];
        if total >= ENOUGH || (total > 0 && (all || at_an_edge)) {
            out.push(Place {
                pos: start + 1 + at,
                matched,
            });
        }
    }
}
