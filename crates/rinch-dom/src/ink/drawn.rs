//! Which glyphs a run draws for which characters, with the glyphs that stand
//! in for hidden default-ignorables set apart (#3148).
//!
//! The shaper (harfrust, as HarfBuzz) hides a default-ignorable that no
//! lookup substituted by giving it the face's space glyph at zero advance.
//! That glyph is the very one a face can give a *base* character (through
//! cmap14, a GSUB ligature with the ignorable, or a cmap entry), and in the
//! glyphs parley hands back nothing tells the two apart. So the run is shaped
//! again here, by the shaper parley uses, with `REMOVE_DEFAULT_IGNORABLES`.
//! In harfrust 0.12 that flag changes what happens after substitution only:
//! where the shaper would put the space glyph in place of a hidden ignorable
//! it deletes the glyph instead (`hide_default_ignorables`), and the
//! ignorable's zero-width positioning is skipped; every other glyph is the
//! same glyph (positions can differ, which ink does not depend on). What is
//! deleted is exactly what stood in for a hidden ignorable, and what is left
//! is exactly what the characters drew.
//!
//! **The inputs.** The run is shaped as parley shapes it
//! (`parley_engine::shape::shaper`): the run's text, one cluster value per
//! character, at the monotone-characters level, the rest of the text as
//! context, the run's face and size, its direction (from its bidi level),
//! its language (the locale of its style), and a shaper instance built from
//! its synthesis's variation settings. Parley adds the style's features and
//! `font-variation-settings`; the layout `inkless_chars` builds sets neither
//! (nor a letter spacing, which would add features turning ligatures off),
//! so none are passed here either. The script is parley's too: its
//! segment's, resolved over the whole text (a character of no script of its
//! own takes the script before it, or the first one in the text, or Latin),
//! which the fork reports as `Run::script` (#3157). Guessing it from the
//! run's own characters, as harfrust does when none is set, differs for a run
//! of characters that all lack one (a digit run at its own bidi level after
//! Arabic, an emoji run in a fallback face), and in a face with
//! script-specific lookups the two shapings differ.
//!
//! Nothing is taken on trust. The run is also shaped without the flag, and
//! that shaping, gathered into parley's units, must be glyph for glyph what
//! parley drew; and each cluster of the second shaping must be whole
//! clusters of the first with only space glyphs taken out. If either fails
//! (a newline parley elides, say), the run's units are parley's own with
//! nothing set apart, which the rule judges more strictly, never less.

use std::ops::Range;

use harfrust::{
    BufferClusterLevel, BufferFlags, Direction, FontRef, GlyphInfo, Language, Script, ShapeOptions,
    ShaperData, ShaperInstance, Tag, UnicodeBuffer, Variation,
};

/// Characters a run draws together, and the glyphs drawn for them.
#[derive(Debug, PartialEq)]
pub(super) struct Unit {
    /// The characters, as a byte range of the text.
    pub(super) range: Range<usize>,
    /// The glyphs drawn for them, but for the ones set apart.
    pub(super) glyphs: Vec<u32>,
    /// How many glyphs were set apart: each stood in for one of the unit's
    /// default-ignorables, which the shaper hid.
    pub(super) hidden: usize,
}

/// The units of `run` (in `text`, in a face whose space glyph is `space`),
/// in text order. A unit is one of parley's (a cluster and its ligature
/// continuations), or several where a hidden ignorable's removal joined
/// their characters.
pub(super) fn units(
    text: &str,
    run: &parley::layout::Run<'_, ()>,
    space: Option<u32>,
) -> Vec<Unit> {
    let drawn = parley_units(run);
    set_apart(text, run, space, &drawn).unwrap_or(drawn)
}

/// Parley's units of `run`: a ligature's glyphs are its first cluster's, so
/// a unit is a cluster and the continuations that follow it.
fn parley_units(run: &parley::layout::Run<'_, ()>) -> Vec<Unit> {
    let mut units: Vec<Unit> = Vec::new();
    for cluster in run.clusters() {
        let range = cluster.text_range();
        match units.last_mut() {
            Some(unit) if cluster.is_ligature_continuation() => {
                unit.range.end = unit.range.end.max(range.end);
            }
            _ => units.push(Unit {
                range,
                glyphs: cluster.glyphs().map(|g| g.id).collect(),
                hidden: 0,
            }),
        }
    }
    units
}

/// `drawn` with the glyphs of hidden ignorables set apart, or `None` where
/// the second shaping cannot be held to what parley drew (module docs).
fn set_apart(
    text: &str,
    run: &parley::layout::Run<'_, ()>,
    space: Option<u32>,
    drawn: &[Unit],
) -> Option<Vec<Unit>> {
    let range = run.text_range();
    let run_text = text.get(range.clone())?;
    let font = run.font();
    let font_ref = FontRef::from_index(font.data.as_ref(), font.index).ok()?;
    let data = ShaperData::new(&font_ref);
    // Parley's instance: the synthesis's variation settings, then the
    // style's `font-variation-settings` (none here).
    let synthesis = run.synthesis();
    let instance = ShaperInstance::from_variations(
        &font_ref,
        synthesis
            .variation_settings()
            .iter()
            .map(|(tag, value)| Variation {
                tag: *tag,
                value: *value,
            }),
    );
    let shaper = data.shaper(&font_ref).instance(Some(&instance)).build();
    // Parley's language: the locale of the style its item began with, which
    // every character of the run shares (parley starts an item where the
    // locale changes), parsed as parley parses it.
    let language = run
        .clusters()
        .next()
        .and_then(|cluster| cluster.style().locale)
        .and_then(|locale| locale.as_str().parse::<Language>().ok());
    // Parley's script: the run's segment's, converted as parley converts it
    // (`parley_engine::shape::shaper::script_to_harfrust`).
    let script = Script::from_iso15924_tag(Tag::new(&run.script().to_bytes()))
        .unwrap_or(harfrust::script::UNKNOWN);
    // Each character's byte offset in `text`, by its index in the run, and
    // the run's end.
    let starts: Vec<usize> = run_text
        .char_indices()
        .map(|(i, _)| range.start + i)
        .chain([range.end])
        .collect();
    let shape = |flags: BufferFlags| -> Option<Vec<Unit>> {
        let mut buffer = UnicodeBuffer::new();
        buffer.set_cluster_level(BufferClusterLevel::MonotoneCharacters);
        for (i, ch) in run_text.chars().enumerate() {
            buffer.add(ch, u32::try_from(i).ok()?);
        }
        buffer.set_pre_context(text.get(..range.start)?);
        buffer.set_post_context(text.get(range.end..)?);
        buffer.set_direction(if run.is_rtl() {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        });
        if let Some(language) = &language {
            buffer.set_language(language.clone());
        }
        buffer.set_script(script);
        buffer.set_flags(flags);
        let options = ShapeOptions::new().point_size(Some(run.font_size()));
        clusters(shaper.shape(buffer, options).glyph_infos(), &starts)
    };
    let as_drawn = shape(BufferFlags::default())?;
    let removed = shape(BufferFlags::REMOVE_DEFAULT_IGNORABLES)?;
    apart(drawn, &as_drawn, removed, space, &mut 0)
}

/// `drawn` (parley's units) with the glyphs of hidden ignorables set apart,
/// from the run shaped again without the flag (`as_drawn`) and with it
/// (`removed`). `None` unless `as_drawn`, gathered into parley's units, is
/// `drawn`, and each unit of `removed` is whole units of `as_drawn` less
/// only space glyphs. Each tiling is walked once, so this is linear in the
/// run's clusters; `steps` counts the units the walks step over.
fn apart(
    drawn: &[Unit],
    as_drawn: &[Unit],
    mut removed: Vec<Unit>,
    space: Option<u32>,
    steps: &mut usize,
) -> Option<Vec<Unit>> {
    if !same(&regroup(as_drawn, &bounds(drawn), steps)?, drawn) {
        return None;
    }
    let start = removed.first().map_or(0, |u| u.range.start);
    let mut walk = Walk::new(as_drawn, start, steps);
    for unit in &mut removed {
        let whole = walk.gather(unit.range.clone(), steps)?;
        unit.hidden = taken_out(&whole.glyphs, &unit.glyphs, space)?;
    }
    // Parley's units, joined wherever a removal joined characters across
    // them: the boundaries both tilings share.
    let removed_bounds = bounds(&removed);
    let shared: Vec<usize> = bounds(drawn)
        .into_iter()
        .filter(|b| removed_bounds.binary_search(b).is_ok())
        .collect();
    regroup(&removed, &shared, steps)
}

/// The shaped clusters of a run in text order, from the shaper's output
/// (`infos`) and each character's byte offset (`starts`, the run's end
/// last). A cluster's characters run from its value to the next cluster's;
/// text before the first cluster is a unit that draws nothing.
fn clusters(infos: &[GlyphInfo], starts: &[usize]) -> Option<Vec<Unit>> {
    let mut runs: Vec<(usize, Vec<u32>)> = Vec::new();
    for info in infos {
        let cluster = usize::try_from(info.cluster).ok()?;
        match runs.last_mut() {
            Some((c, glyphs)) if *c == cluster => glyphs.push(info.glyph_id),
            _ => runs.push((cluster, vec![info.glyph_id])),
        }
    }
    runs.sort_by_key(|(c, _)| *c);
    let chars = starts.len().checked_sub(1)?;
    let mut units = Vec::with_capacity(runs.len() + 1);
    let first = runs.first().map_or(chars, |(c, _)| *c);
    if first > 0 {
        units.push(Unit {
            range: *starts.first()?..*starts.get(first)?,
            glyphs: Vec::new(),
            hidden: 0,
        });
    }
    for (k, (c, glyphs)) in runs.iter().enumerate() {
        let end = runs.get(k + 1).map_or(chars, |(n, _)| *n);
        // A cluster value met twice apart is not a monotone run.
        if *c >= end {
            return None;
        }
        units.push(Unit {
            range: *starts.get(*c)?..*starts.get(end)?,
            glyphs: glyphs.clone(),
            hidden: 0,
        });
    }
    Some(units)
}

/// Whether `a` and `b` are the same units drawing the same glyphs. The
/// order of a unit's glyphs is not compared: parley gathers a right-to-left
/// unit's clusters in visual order, and ink does not depend on it.
fn same(a: &[Unit], b: &[Unit]) -> bool {
    let sorted = |glyphs: &[u32]| {
        let mut glyphs = glyphs.to_vec();
        glyphs.sort_unstable();
        glyphs
    };
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.range == b.range && a.hidden == b.hidden && sorted(&a.glyphs) == sorted(&b.glyphs)
        })
}

/// The boundaries of a tiling: each unit's start, and the last one's end.
fn bounds(units: &[Unit]) -> Vec<usize> {
    units
        .iter()
        .map(|u| u.range.start)
        .chain(units.last().map(|u| u.range.end))
        .collect()
}

/// `units` (a tiling of a range, in text order) gathered into the units
/// between consecutive `bounds`: glyphs concatenated, set-apart counts
/// summed. `None` unless `units` tile exactly `bounds`' span and no
/// unit crosses a bound. `steps` counts the units stepped over.
fn regroup(units: &[Unit], bounds: &[usize], steps: &mut usize) -> Option<Vec<Unit>> {
    let start = bounds.first().copied().unwrap_or_default();
    let mut walk = Walk::new(units, start, steps);
    bounds
        .windows(2)
        .map(|pair| walk.gather(pair[0]..pair[1], steps))
        .collect()
}

/// One pass along a tiling in text order, gathering consecutive units into
/// larger ones. Each unit is stepped over once, whatever is gathered, which
/// keeps a run's judgment linear in its clusters: gathering each unit by a
/// search from the tiling's start made a 100,000-character line take
/// seconds (#3150).
struct Walk<'a> {
    /// The units not yet stepped over.
    rest: std::slice::Iter<'a, Unit>,
}

impl<'a> Walk<'a> {
    /// A walk along `units` (in text order) from the first unit that starts
    /// at or after `start`.
    fn new(units: &'a [Unit], start: usize, steps: &mut usize) -> Self {
        let skipped = units.iter().take_while(|u| u.range.start < start).count();
        *steps += skipped;
        Walk {
            rest: units[skipped..].iter(),
        }
    }

    /// The next units, which must tile exactly `range`, gathered into one:
    /// glyphs concatenated, set-apart counts summed. `None` where the next
    /// unit does not start at `range`'s start, or one crosses its end.
    fn gather(&mut self, range: Range<usize>, steps: &mut usize) -> Option<Unit> {
        let mut unit = Unit {
            range: range.clone(),
            glyphs: Vec::new(),
            hidden: 0,
        };
        let mut at = range.start;
        while at < range.end {
            let next = self.rest.next()?;
            *steps += 1;
            if next.range.start != at || next.range.end > range.end {
                return None;
            }
            unit.glyphs.extend_from_slice(&next.glyphs);
            unit.hidden += next.hidden;
            at = next.range.end;
        }
        Some(unit)
    }
}

/// How many glyphs `kept` lacks of `whole`: `None` unless `kept` is `whole`
/// with only copies of `space` taken out.
fn taken_out(whole: &[u32], kept: &[u32], space: Option<u32>) -> Option<usize> {
    let mut whole = whole.to_vec();
    let mut kept = kept.to_vec();
    whole.sort_unstable();
    kept.sort_unstable();
    let mut taken = 0;
    let mut k = kept.iter().peekable();
    for glyph in whole {
        if k.peek() == Some(&&glyph) {
            k.next();
        } else if Some(glyph) == space {
            taken += 1;
        } else {
            return None;
        }
    }
    k.next().is_none().then_some(taken)
}

#[cfg(test)]
mod tests;
