//! What a laid-out paragraph keeps of Parley's data, per character.
//!
//! Every inline formatting context keeps its whole `parley::Layout` for as long
//! as it lives, so that a width change breaks its lines again without shaping:
//! the per-character shaping input (`Character`), the shaped clusters, the
//! glyphs that do not fit in their cluster, the runs and the style table. On
//! the mem-probe's text page (3000 paragraphs, ~1.3 million characters) that
//! was ~70 MiB, about 54 bytes a character, before the parley fork's
//! text-memory change (see `docs/internals/dependencies.md`, Parley Fork):
//!
//! - `Character` 12 → 8 bytes (its whitespace class and grapheme start are
//!   flag bits),
//! - `ShapedCluster` 20 → 16 bytes (it stores where its characters start; they
//!   end where the next cluster's start),
//! - no glyph array reserved one a character (most clusters hold their glyph
//!   inline, so it was 16 bytes a character of capacity nothing used), and the
//!   shaping results shrunk to fit once built,
//! - a style's underline and strikethrough boxed (each held a whole brush).
//!
//! `Layout::heap_bytes` (the fork's) counts every vector a layout holds,
//! capacity included, so a regression in any of them moves these numbers.
//! The bounds below are under what the parley before that change kept in
//! its per-character records alone (12 + 20 + 16 = 48 bytes a character).

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

/// Latin prose with a few styled spans, as a document paragraph is.
const PROSE: &str = "The quick brown fox jumps over the lazy dog while the \
    patient reader follows along, counting every letter twice. ";

fn el(doc: &mut RinchDocument, parent: NodeId, tag: &str, style: &str) -> NodeId {
    let e = doc.create_element(tag);
    if !style.is_empty() {
        doc.set_attribute(e, "style", style);
    }
    doc.append_child(parent, e);
    e
}

fn txt(doc: &mut RinchDocument, parent: NodeId, s: &str) {
    let t = doc.create_text(s);
    doc.append_child(parent, t);
}

/// A paragraph at most 400px wide of `repeats` sentences, every third in a bold, italic
/// or coloured span; returns the document and the paragraph's character count.
fn paragraph(repeats: usize) -> (RinchDocument, usize) {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let p = el(&mut doc, body, "p", "max-width: 400px; font-size: 16px");
    for i in 0..repeats {
        match i % 3 {
            0 => txt(&mut doc, p, PROSE),
            1 => {
                let b = el(&mut doc, p, "b", "");
                txt(&mut doc, b, PROSE);
            }
            _ => {
                let s = el(
                    &mut doc,
                    p,
                    "span",
                    "font-style: italic; color: rgb(200, 0, 0)",
                );
                txt(&mut doc, s, PROSE);
            }
        }
    }
    doc.resolve_layout(800.0, 600.0);
    (doc, PROSE.chars().count() * repeats)
}

/// The heap bytes the paragraph's Parley layout keeps, per character.
fn retained_per_char(doc: &RinchDocument, chars: usize) -> f64 {
    let layouts: Vec<usize> = doc
        .tree
        .nodes
        .iter()
        .filter_map(|(_, n)| n.text_layout.as_ref().map(|l| l.layout.heap_bytes()))
        .collect();
    assert_eq!(layouts.len(), 1, "one inline formatting context");
    layouts[0] as f64 / chars as f64
}

/// A long paragraph keeps at most 34 bytes a character (31.7 when this was
/// written): 24 for its two per-character records, a `Character` (8) and a
/// `ShapedCluster` (16, one a character in Latin text), about 2 for its runs
/// (a run a sentence here, as the font changes each sentence), and about 6
/// for its line boxes (`LineData` and the line items, a line about 57
/// characters, kept with the capacity the line breaker grew them to). The
/// same paragraph kept about 56 before: a glyph array of one 16-byte `Glyph`
/// a byte of text that only multi-glyph clusters use, a 12-byte `Character`
/// and a 20-byte `ShapedCluster`.
#[test]
fn a_laid_out_paragraph_keeps_under_34_bytes_a_character() {
    let (doc, chars) = paragraph(60);
    let per_char = retained_per_char(&doc, chars);
    assert!(
        per_char <= 34.0,
        "{per_char:.1} bytes a character retained over {chars} characters"
    );
    // The floor: the two per-character records cannot be shared away.
    assert!(
        per_char >= 24.0,
        "{per_char:.1}: is the count missing a vector?"
    );
}

/// The bound holds for a short paragraph too, where the per-layout tables
/// (runs, styles, font instances) weigh more per character: what was trimmed
/// is per character, not only a long paragraph's slack.
#[test]
fn a_short_paragraph_keeps_its_per_layout_tables_small() {
    let (doc, chars) = paragraph(3);
    let per_char = retained_per_char(&doc, chars);
    assert!(
        per_char <= 40.0,
        "{per_char:.1} bytes a character retained over {chars} characters"
    );
}

/// Laying the paragraph out again narrower and then at its first width gives
/// the lines the first layout gave: the shrunk, start-only clusters break the
/// same way each time.
#[test]
fn breaking_again_at_another_width_and_back_gives_the_same_lines() {
    let (mut doc, _) = paragraph(12);
    let lines = |doc: &RinchDocument| -> Vec<(std::ops::Range<usize>, u32)> {
        let n = doc
            .tree
            .nodes
            .iter()
            .find_map(|(_, n)| n.text_layout.as_ref())
            .expect("an inline formatting context");
        n.layout
            .lines()
            .map(|l| (l.text_range(), l.metrics().advance.to_bits()))
            .collect()
    };
    let first = lines(&doc);
    assert!(
        first.len() > 5,
        "the paragraph wraps: {} lines",
        first.len()
    );
    doc.resolve_layout(300.0, 600.0);
    let narrow = lines(&doc);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(lines(&doc), first);
    assert!(
        narrow.len() > first.len(),
        "the narrower width breaks into more lines: {} narrow, {} at first",
        narrow.len(),
        first.len()
    );
}
