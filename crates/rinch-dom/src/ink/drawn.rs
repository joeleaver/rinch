//! Which glyphs a run draws for which characters, with the glyphs that stand
//! in for hidden default-ignorables set apart (#3148).
//!
//! The shaper (harfrust, as HarfBuzz) hides a default-ignorable that no
//! lookup substituted by giving it the face's space glyph at zero advance.
//! That glyph is the very one a face can give a *base* character (through
//! cmap14, a GSUB ligature with the ignorable, or a cmap entry), and in the
//! glyphs parley hands back nothing tells the two apart. So the run is shaped
//! again here, by the shaper parley uses, with the same inputs and
//! `REMOVE_DEFAULT_IGNORABLES`. In harfrust 0.12 that flag changes what
//! happens after substitution only: where the shaper would put the space
//! glyph in place of a hidden ignorable it deletes the glyph instead
//! (`hide_default_ignorables`), and the ignorable's zero-width positioning is
//! skipped; every other glyph is the same glyph (positions can differ, which
//! ink does not depend on). What is deleted is exactly what stood in for a
//! hidden ignorable, and what is left is exactly what the characters drew.
//!
//! Nothing is taken on trust. The run is also shaped without the flag, and
//! that shaping, gathered into parley's units, must be glyph for glyph what
//! parley drew; and each cluster of the second shaping must be whole
//! clusters of the first with only space glyphs taken out. If either fails
//! (inputs this module does not reproduce, such as an explicit script,
//! features or a newline parley elides), the run's units are parley's own
//! with nothing set apart, which the rule judges more strictly, never less.

use std::ops::Range;

use harfrust::{
    BufferClusterLevel, BufferFlags, Direction, FontRef, GlyphInfo, ShapeOptions, ShaperData,
    ShaperInstance, UnicodeBuffer,
};
use skrifa::raw::types::F2Dot14;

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

/// The units of `run` (in `text`, at the variation coordinates `coords`, in
/// a face whose space glyph is `space`), in text order. A unit is one of
/// parley's (a cluster and its ligature continuations), or several where a
/// hidden ignorable's removal joined their characters.
pub(super) fn units(
    text: &str,
    run: &parley::layout::Run<'_, ()>,
    coords: &[F2Dot14],
    space: Option<u32>,
) -> Vec<Unit> {
    let drawn = parley_units(run);
    set_apart(text, run, coords, space, &drawn).unwrap_or(drawn)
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
    coords: &[F2Dot14],
    space: Option<u32>,
    drawn: &[Unit],
) -> Option<Vec<Unit>> {
    let range = run.text_range();
    let run_text = text.get(range.clone())?;
    let font = run.font();
    let font_ref = FontRef::from_index(font.data.as_ref(), font.index).ok()?;
    let data = ShaperData::new(&font_ref);
    let instance = ShaperInstance::from_coords(&font_ref, coords.iter().copied());
    let shaper = data.shaper(&font_ref).instance(Some(&instance)).build();
    // Each character's byte offset in `text`, by its index in the run, and
    // the run's end.
    let starts: Vec<usize> = run_text
        .char_indices()
        .map(|(i, _)| range.start + i)
        .chain([range.end])
        .collect();
    // As parley shapes a run (`parley_engine::shape::shaper`): one cluster
    // value per character, its index in the run, at the monotone-characters
    // level, the rest of the text as context.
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
        buffer.guess_segment_properties();
        buffer.set_flags(flags);
        let options = ShapeOptions::new().point_size(Some(run.font_size()));
        clusters(shaper.shape(buffer, options).glyph_infos(), &starts)
    };
    let as_drawn = shape(BufferFlags::default())?;
    if !same(&regroup(&as_drawn, &bounds(drawn))?, drawn) {
        return None;
    }
    let mut removed = shape(BufferFlags::REMOVE_DEFAULT_IGNORABLES)?;
    for unit in &mut removed {
        let whole = regroup(&as_drawn, &[unit.range.start, unit.range.end])?;
        unit.hidden = taken_out(&whole.first()?.glyphs, &unit.glyphs, space)?;
    }
    // Parley's units, joined wherever a removal joined characters across
    // them: the boundaries both tilings share.
    let removed_bounds = bounds(&removed);
    let shared: Vec<usize> = bounds(drawn)
        .into_iter()
        .filter(|b| removed_bounds.binary_search(b).is_ok())
        .collect();
    regroup(&removed, &shared)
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
/// unit crosses a bound.
fn regroup(units: &[Unit], bounds: &[usize]) -> Option<Vec<Unit>> {
    let mut out = Vec::with_capacity(bounds.len().saturating_sub(1));
    let start = bounds.first().copied().unwrap_or_default();
    let mut rest = units.iter().skip_while(|u| u.range.start < start);
    for pair in bounds.windows(2) {
        let mut unit = Unit {
            range: pair[0]..pair[1],
            glyphs: Vec::new(),
            hidden: 0,
        };
        let mut at = pair[0];
        while at < pair[1] {
            let next = rest.next()?;
            if next.range.start != at || next.range.end > pair[1] {
                return None;
            }
            unit.glyphs.extend_from_slice(&next.glyphs);
            unit.hidden += next.hidden;
            at = next.range.end;
        }
        out.push(unit);
    }
    Some(out)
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
mod tests {
    use super::*;

    fn unit(range: Range<usize>, glyphs: &[u32], hidden: usize) -> Unit {
        Unit {
            range,
            glyphs: glyphs.to_vec(),
            hidden,
        }
    }

    #[test]
    fn taken_out_counts_only_space_glyphs() {
        assert_eq!(taken_out(&[5, 3, 5], &[5], Some(3)), None);
        assert_eq!(taken_out(&[5, 3, 3], &[5], Some(3)), Some(2));
        assert_eq!(taken_out(&[5, 3], &[3, 5], Some(3)), Some(0));
        assert_eq!(taken_out(&[5], &[5, 3], Some(3)), None);
        assert_eq!(taken_out(&[3], &[], None), None);
    }

    #[test]
    fn regroup_refuses_a_unit_across_a_bound() {
        let units = [unit(0..2, &[1], 0), unit(2..5, &[2, 3], 1)];
        assert_eq!(
            regroup(&units, &[0, 5]),
            Some(vec![unit(0..5, &[1, 2, 3], 1)])
        );
        assert_eq!(regroup(&units, &[0, 3, 5]), None);
        assert_eq!(regroup(&units, &[0, 2, 6]), None);
    }
}
