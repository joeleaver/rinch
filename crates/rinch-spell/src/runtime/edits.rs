//! Keeping marks across an edit: the changed bytes, marks moved through the
//! change, and the region that needs checking again.

use std::ops::Range;

/// The part of `old` and `new` that differs, as `(start, old_end, new_end)`
/// byte offsets on char boundaries: `old[start..old_end]` became
/// `new[start..new_end]`. `None` when the texts are equal.
pub fn text_change(old: &str, new: &str) -> Option<(usize, usize, usize)> {
    if old == new {
        return None;
    }
    let (ob, nb) = (old.as_bytes(), new.as_bytes());
    let mut prefix = ob.iter().zip(nb).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(prefix) || !new.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let max_suffix = ob.len().min(nb.len()) - prefix;
    let mut suffix = ob
        .iter()
        .rev()
        .zip(nb.iter().rev())
        .take(max_suffix)
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix) {
        suffix -= 1;
    }
    Some((prefix, old.len() - suffix, new.len() - suffix))
}

/// Moves `marks` (byte ranges of `old`) through the change
/// [`text_change`]`(old, new)` reports: a mark before it stays, a mark after
/// it shifts by the change in length, and a mark the change touches is
/// dropped (its word changed and is checked again) — except one the change
/// only abuts with inserted white space, a space typed after a word, which
/// leaves the word as it was.
pub fn map_through_edit(marks: &mut Vec<Range<usize>>, change: (usize, usize, usize), new: &str) {
    let (start, old_end, new_end) = change;
    let inserted = &new[start..new_end];
    let space_after = inserted.chars().next().is_some_and(char::is_whitespace);
    let space_before = inserted
        .chars()
        .next_back()
        .is_some_and(char::is_whitespace);
    marks.retain_mut(|m| {
        if m.end < start || (m.end == start && space_after) {
            true
        } else if m.start > old_end || (m.start == old_end && space_before) {
            m.start = m.start - old_end + new_end;
            m.end = m.end - old_end + new_end;
            true
        } else {
            false
        }
    });
}

/// The part of `new` to check again after the change [`text_change`]
/// reports: the changed bytes widened to the white space around them, so
/// every word the change touches (and a URL or address around it, which the
/// skip rules judge whole) is checked whole. An inserted text that starts
/// (ends) with white space is not widened backward (forward): a space typed
/// after a word leaves that word as it was.
pub fn edit_region(new: &str, change: (usize, usize, usize)) -> Range<usize> {
    let (start, _, end) = change;
    let inserted = &new[start..end];
    let widened = widen_to_tokens(new, start..end);
    let from = if inserted.chars().next().is_some_and(char::is_whitespace) {
        start
    } else {
        widened.start
    };
    let to = if inserted
        .chars()
        .next_back()
        .is_some_and(char::is_whitespace)
    {
        end
    } else {
        widened.end
    };
    from..to
}

/// `range` of `text` widened to the white space on either side.
pub fn widen_to_tokens(text: &str, range: Range<usize>) -> Range<usize> {
    let start = text[..range.start]
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or(0, |(i, c)| i + c.len_utf8());
    let end = text[range.end..]
        .char_indices()
        .find(|(_, c)| c.is_whitespace())
        .map_or(text.len(), |(i, _)| range.end + i);
    start..end
}

/// Adds `range` to a sorted list of disjoint ranges, merging what it touches.
pub fn add_range(ranges: &mut Vec<Range<usize>>, range: Range<usize>) {
    let mut range = range;
    let mut out = Vec::with_capacity(ranges.len() + 1);
    let mut placed = false;
    for r in ranges.drain(..) {
        if r.end < range.start {
            out.push(r);
        } else if r.start > range.end {
            if !placed {
                out.push(range.clone());
                placed = true;
            }
            out.push(r);
        } else {
            range = range.start.min(r.start)..range.end.max(r.end);
        }
    }
    if !placed {
        out.push(range);
    }
    *ranges = out;
}
