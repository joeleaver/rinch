//! The minimal text splice, and resyncing the marks and atoms it touched.

use std::collections::BTreeSet;

use yrs::types::Attrs as YAttrs;
use yrs::{Any, Text, TextRef, TransactionMut};

use rinch_editor_core::Attrs;

use crate::atoms::{AtomChar, scan_text, write_atom_change, write_own_value};
use crate::attr_value::encode_mark_value;
use crate::steps::Hunk;

use super::*;

/// Minimal common-prefix/suffix splice: replace only the changed middle (between the
/// `(prefix, suffix)` runs [`text_splice_bounds`] keeps) so unchanged characters keep
/// their CRDT identity (and merge across peers). yrs has no
/// `update_text` equivalent, so the diff is computed here and applied as a
/// remove-then-insert pair, converted from char offsets into UTF-16 code units.
pub(crate) fn splice_min(
    txn: &mut TransactionMut,
    text: &TextRef,
    o: &[char],
    n: &[char],
    hunk: &Hunk,
) {
    let ins: String = n[hunk.new.clone()].iter().collect();

    let at: u32 = o[..hunk.old.start]
        .iter()
        .map(|c| c.len_utf16() as u32)
        .sum();
    let del_u16: u32 = o[hunk.old.clone()]
        .iter()
        .map(|c| c.len_utf16() as u32)
        .sum();
    if del_u16 > 0 {
        text.remove_range(txn, at, del_u16);
    }
    if !ins.is_empty() {
        text.insert(txn, at, &ins);
    }
}

/// Whether the splice turning `old` into `new` inserts text right after a char that
/// carries a non-inclusive mark (`per_char`) and is not an inline atom, **and** the first
/// inserted char carries exactly the marks the char after the insertion point carries
/// (nothing, at the block's end): the one case [`splice_min_with_marks`] is for. Only
/// then does `insert_with_attributes` walk past every formatting marker between the
/// two chars and write none of its own. Anywhere else it stops at the first marker
/// whose value differs and writes `{link:null} X {link:old}`, and that trailing
/// restore depends on the link's original end marker: a peer's concurrent removal of
/// the link deletes it, and the restore brings the link back over the following text
/// (review of #901, round 2 — a bold link, or an image right after the link). An atom is left out on purpose: an insert that
/// steps past an image's end marker instead of clearing its own char is exposed to a
/// peer's concurrent `src` change re-writing that marker, and a literal U+FFFC absorbed
/// into the image's `@atom` range reads back as a second image (measured) — the
/// insert-then-clear path of [`resync_marks`] is right for an atom.
pub(super) fn inserts_after_non_inclusive(
    o: &[char],
    old_marks: &[SpanMark],
    target: &[SpanMark],
    per_char: &BTreeSet<String>,
    hunk: &Hunk,
) -> bool {
    if per_char.is_empty() {
        return false;
    }
    if hunk.old.start == 0 || hunk.new.is_empty() {
        return false;
    }
    let at = |marks: &[SpanMark], i: usize| -> Vec<(String, Attrs)> {
        let mut v: Vec<(String, Attrs)> = marks
            .iter()
            .filter(|m| m.start <= i && i < m.end)
            .map(|m| (m.name.clone(), m.attrs.clone()))
            .collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    };
    let before = at(old_marks, hunk.old.start - 1);
    if !before.iter().any(|(name, _)| per_char.contains(name))
        || before.iter().any(|(name, _)| name == ATOM_MARK)
    {
        return false;
    }
    let after = if hunk.old.end == o.len() {
        Vec::new()
    } else {
        at(old_marks, hunk.old.end)
    };
    at(target, hunk.new.start) == after
}

/// [`splice_min`], but the inserted chars are written **with** the formatting `target`
/// gives them (`insert_with_attributes`) rather than inheriting whatever surrounds the
/// insertion point. Used when the text is inserted right after a char carrying a
/// non-inclusive mark such as `link` ([`inserts_after_non_inclusive`]).
///
/// Why it matters (review of #901, D2): a char typed right after a link is plain in the
/// model, but a plain `insert` puts it *inside* the link's range in the CRDT, and the
/// clear that [`resync_marks`] then writes over it (`format(X, link: null)`) also
/// deletes the link's own end marker as redundant. A peer's concurrent formatting that
/// relied on that marker — extending the link over the text after it, or linking that
/// text elsewhere — then lost to the typer's null, which governed everything after the
/// typed char. Inserted with its attributes, the char steps past the existing end
/// marker (yrs `minimize_attr_changes`) and writes no markers at all, so nothing a peer
/// depends on is touched; where no end marker exists (the link ends its block) it
/// writes a clear of its own, which is the same thing the resync would have written.
///
/// yrs unsets every current attribute an insert does not name, so each inserted run
/// carries its **whole** target mark set, not only the per-char ones; the chars are
/// grouped into runs of equal attributes, one insert per run.
pub(super) fn splice_min_with_marks(
    txn: &mut TransactionMut,
    text: &TextRef,
    o: &[char],
    n: &[char],
    target: &[SpanMark],
    hunk: &Hunk,
) {
    let mut at: u32 = o[..hunk.old.start]
        .iter()
        .map(|c| c.len_utf16() as u32)
        .sum();
    let del_u16: u32 = o[hunk.old.clone()]
        .iter()
        .map(|c| c.len_utf16() as u32)
        .sum();
    if del_u16 > 0 {
        text.remove_range(txn, at, del_u16);
    }
    let attrs_at = |p: usize| -> YAttrs {
        target
            .iter()
            .filter(|m| m.start <= p && p < m.end)
            .map(|m| (m.name.as_str().into(), encode_mark_value(&m.attrs)))
            .collect()
    };
    let end = hunk.new.end;
    let mut i = hunk.new.start;
    while i < end {
        let attrs = attrs_at(i);
        let start = i;
        while i < end && attrs_at(i) == attrs {
            i += 1;
        }
        let run: String = n[start..i].iter().collect();
        let run_u16: u32 = n[start..i].iter().map(|c| c.len_utf16() as u32).sum();
        text.insert_with_attributes(txn, at, &run, attrs);
        at += run_u16;
    }
}

/// Apply one mark span as a formatting attribute over a `Text` range. A zero-length
/// span is skipped — there is nothing to format, and the model never produces one.
pub(super) fn apply_mark(txn: &mut TransactionMut, text: &TextRef, s: &str, m: &SpanMark) {
    let (at, len) = u16_span(s, m.start, m.end);
    if len == 0 {
        return;
    }
    let attrs = YAttrs::from([(m.name.as_str().into(), encode_mark_value(&m.attrs))]);
    text.format(txn, at, len, attrs);
}

/// Bring a `Text`'s formatting attributes in step with `target` by **per-span
/// difference**: clear only the spans no longer present (`current \ target`, via the
/// Yjs convention that a `null` attribute value removes that format), apply only the
/// spans that are new (`target \ current`). A span is a `(name, attrs, range)` run —
/// the finest granularity the canonical span lists carry — so a mark the edit did not
/// touch is not written at all.
///
/// It must not be: re-applying an unchanged mark gives it a fresh CRDT write that
/// outlives a peer's *concurrent removal* of that very mark (issue #193). Both peers
/// still converged — on a document that silently resurrected what the peer deleted.
/// A mark the local edit really changed is still cleared/re-added, which is the honest
/// same-mark conflict.
///
/// `current` is the text's present string and `current_marks` the spans read out of it
/// (both **after** any splice), so the ranges being cleared are the live ones. Two
/// spans of one name never overlap (both lists are canonical, coalesced runs), so a
/// clear cannot blank a *kept* span of the same name — and all clears run before all
/// applies, so a span that changed extent (cleared at the old range, re-applied at the
/// new) nets out to exactly the new range.
///
/// An **inline atom**'s [`ATOM_MARK`] attribute is the one exception: it is diffed **per
/// char** by [`resync_atoms`], never per span. A span is too coarse for it,
/// because yrs extends a formatted range over an insert at its end boundary: a char
/// typed right after an image lands inside the image's `@atom` range at the CRDT level
/// while the model holds it as plain text, so the current span covers `[image, typed]`
/// with one value against a target of `[image]`. Diffed per span, that clears the image
/// char too and re-applies its attrs as a fresh write, which outlives a peer's
/// concurrent change of those attrs — the #193 resurrection, reached by typing one
/// letter after a picture (review of #838). Per char, the image's own char is unchanged
/// and is not written; only the stray char is cleared. Two *identical adjacent* atoms
/// coalesce into one span the same way, and per-char diffing stops an edit of one from
/// rewriting the other. An atom whose attrs changed is not reformatted at all: the
/// change is written per attribute under its identity (`crate::atoms`).
///
/// A **non-inclusive** mark (`per_char`: the names the caller found with
/// `MarkSpec::inclusive == false` on the model — the starter kit's `link`) is the same
/// shape and is diffed per char for the same reason: a char that lands inside a
/// link's range in the CRDT while the model holds it plain would, per span, clear the
/// link and write it again, reverting a peer's concurrent change of its `href` or
/// bringing back a link the peer removed. (A char *typed* right after a link no longer
/// lands inside: [`splice_min_with_marks`] inserts it outside the range, because the
/// clear this pass would write over it also deletes the link's end marker, which a
/// peer's concurrent extension of the link depends on.) Every other mark
/// stays per span: it is inclusive in the model too, so a char typed at its end
/// carries it and there is no stray to clear — and the review of #838 found that
/// diffing *every* mark per char loses a peer's concurrent link change in a typing
/// shape of its own.
///
/// A yrs formatting clear is per *attribute key*, so a peer clearing `bold` over the
/// atom's char cannot take `@atom` with it. Writing the attribute *with* the
/// placeholder's insert (`insert_with_attributes`) instead would not prevent the
/// boundary inheritance [`is_atom_char`] describes either — it is the same format
/// markers around the same char.
pub(super) fn resync_marks(
    txn: &mut TransactionMut,
    text: &TextRef,
    current: &str,
    current_marks: &[SpanMark],
    target: &[SpanMark],
    per_char: &BTreeSet<String>,
    inserted: &[std::ops::Range<usize>],
) {
    let is_per_char = |name: &str| name == ATOM_MARK || per_char.contains(name);
    resync_atoms(txn, text, current, current_marks, target, inserted);
    for name in per_char {
        resync_per_char(txn, text, current, current_marks, target, name);
    }
    for m in current_marks {
        if is_per_char(&m.name) || target.contains(m) {
            continue;
        }
        let (at, len) = u16_span(current, m.start, m.end);
        if len == 0 {
            continue;
        }
        text.format(
            txn,
            at,
            len,
            YAttrs::from([(m.name.as_str().into(), Any::Null)]),
        );
    }
    for m in target {
        if !is_per_char(&m.name) && !current_marks.contains(m) {
            apply_mark(txn, text, current, m);
        }
    }
}

/// The per-char half of [`resync_marks`] for one attribute `name` — [`ATOM_MARK`], or a
/// non-inclusive mark (see there for why each). Clears the attribute from every maximal
/// run of chars that carry it now and should not, then writes it over every maximal run
/// of chars whose target value differs from the current one — and over nothing else,
/// so a char that already carries its target value gets no write at all. Costs nothing
/// when neither side holds the attribute.
fn resync_per_char(
    txn: &mut TransactionMut,
    text: &TextRef,
    current: &str,
    current_marks: &[SpanMark],
    target: &[SpanMark],
    name: &str,
) {
    if !current_marks.iter().chain(target).any(|m| m.name == name) {
        return;
    }
    let n = current.chars().count();
    let per_char = |spans: &[SpanMark]| -> Vec<Option<Attrs>> {
        let mut v = vec![None; n];
        for m in spans.iter().filter(|m| m.name == name) {
            for slot in &mut v[m.start.min(n)..m.end.min(n)] {
                *slot = Some(m.attrs.clone());
            }
        }
        v
    };
    let (cur, tgt) = (per_char(current_marks), per_char(target));

    // Clears first: a char that carries the attribute and should carry none.
    let mut i = 0;
    while i < n {
        if cur[i].is_none() || tgt[i].is_some() {
            i += 1;
            continue;
        }
        let start = i;
        while i < n && cur[i].is_some() && tgt[i].is_none() {
            i += 1;
        }
        let (at, len) = u16_span(current, start, i);
        text.format(txn, at, len, YAttrs::from([(name.into(), Any::Null)]));
    }
    // Then writes: a char whose target value is not what it carries now. A run is
    // extended only while the target value stays the same, so one write never spans two
    // different atoms.
    let mut i = 0;
    while i < n {
        let Some(want) = tgt[i].as_ref().filter(|w| cur[i].as_ref() != Some(*w)) else {
            i += 1;
            continue;
        };
        let start = i;
        while i < n && tgt[i].as_ref() == Some(want) && cur[i].as_ref() != Some(want) {
            i += 1;
        }
        apply_mark(
            txn,
            text,
            current,
            &SpanMark {
                name: name.into(),
                attrs: want.clone(),
                start,
                end: i,
            },
        );
    }
}

/// The [`ATOM_MARK`] half of [`resync_marks`]: [`resync_per_char`]'s per-char diff,
/// with an atom whose attrs changed written as `crate::atoms` says rather than by
/// rewriting its `@atom` value.
///
/// * A char that carries `@atom` and should carry none is cleared, as any per-char
///   attribute is (a char typed right after an image inherits the image's value).
/// * A char the splice inserted (`inserted`, in `current`'s offsets) that should be an
///   atom is written with its whole value, named for its own char (`@for`, no `@id`,
///   no `atoms` entry), whatever it inherited ([`write_own_value`], #1851). Its char
///   is its identity from then on. A build from before per-attribute merging (#1503)
///   refuses the reserved key.
/// * A char that should be an atom and carries no `@atom` is written the same way.
/// * A char the diff kept as the same atom ([`text_splice_bounds`]) with other attrs
///   gets one `atoms` entry per attr that changed, so a peer's concurrent change of
///   another attr is kept.
/// * Anything else (another type of atom) is rewritten whole under a fresh identity.
fn resync_atoms(
    txn: &mut TransactionMut,
    text: &TextRef,
    current: &str,
    current_marks: &[SpanMark],
    target: &[SpanMark],
    inserted: &[std::ops::Range<usize>],
) {
    if !current_marks
        .iter()
        .chain(target)
        .any(|m| m.name == ATOM_MARK)
    {
        return;
    }
    let n = current.chars().count();
    let per_char = |spans: &[SpanMark]| -> Vec<Option<Attrs>> {
        let mut v = vec![None; n];
        for m in spans.iter().filter(|m| m.name == ATOM_MARK) {
            for slot in &mut v[m.start.min(n)..m.end.min(n)] {
                *slot = Some(m.attrs.clone());
            }
        }
        v
    };
    let (cur, tgt) = (per_char(current_marks), per_char(target));

    // Clears first, by maximal runs.
    let mut i = 0;
    while i < n {
        if cur[i].is_none() || tgt[i].is_some() {
            i += 1;
            continue;
        }
        let start = i;
        while i < n && cur[i].is_some() && tgt[i].is_none() {
            i += 1;
        }
        let (at, len) = u16_span(current, start, i);
        text.format(txn, at, len, YAttrs::from([(ATOM_MARK.into(), Any::Null)]));
    }
    // Then each atom whose value is not what the model holds. The chars as written are
    // read once, and only when an atom's attrs changed.
    let mut written: Option<Vec<AtomChar>> = None;
    for i in 0..n {
        let Some(want) = tgt[i].as_ref() else {
            continue;
        };
        match cur[i].as_ref() {
            // A char this change inserted is written with its whole value, whatever it
            // inherited from the atom before it (yrs extends a range over an insert at
            // its end), and so is a char that should be an atom and carries none. The
            // value names its own char ([`write_own_value`], #1851): no two atoms ever
            // share formatting markers, which a peer's concurrent delete would remove.
            None => {
                let (at, _) = u16_span(current, i, i + 1);
                write_own_value(txn, text, at, want);
            }
            Some(_) if inserted.iter().any(|r| r.contains(&i)) => {
                let (at, _) = u16_span(current, i, i + 1);
                write_own_value(txn, text, at, want);
            }
            Some(have) if have == want => {}
            Some(have) => {
                if written.is_none() {
                    // A read of what this transaction already wrote cannot fail where
                    // the read of `current` just succeeded; an error leaves the atom
                    // unwritten rather than half-written.
                    written = Some(scan_text(txn, text).map(|s| s.atoms).unwrap_or_default());
                }
                let Some(atom) = written
                    .as_ref()
                    .and_then(|w| w.iter().find(|a| a.index == i))
                    .cloned()
                else {
                    continue;
                };
                write_atom_change(txn, text, &atom, have, want);
            }
        }
    }
}
