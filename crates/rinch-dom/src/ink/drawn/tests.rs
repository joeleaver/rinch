use super::*;

fn unit(range: Range<usize>, glyphs: &[u32], hidden: usize) -> Unit {
    Unit {
        range,
        glyphs: glyphs.to_vec(),
        hidden,
    }
}

/// The face's space glyph in these tilings.
const SPACE: u32 = 3;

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
        regroup(&units, &[0, 5], &mut 0),
        Some(vec![unit(0..5, &[1, 2, 3], 1)])
    );
    assert_eq!(regroup(&units, &[0, 3, 5], &mut 0), None);
    assert_eq!(regroup(&units, &[0, 2, 6], &mut 0), None);
}

/// A base (glyph 9) followed by a joiner, which the shaper hid in the space
/// glyph: shaped again, each removal joins the two into one unit, and the
/// space glyph is set apart.
#[test]
fn a_hidden_ignorables_glyph_is_set_apart() {
    let drawn = [unit(0..1, &[9], 0), unit(1..4, &[SPACE], 0)];
    let removed = vec![unit(0..4, &[9], 0)];
    assert_eq!(
        apart(&drawn, &drawn, removed, Some(SPACE), &mut 0),
        Some(vec![unit(0..4, &[9], 1)])
    );
}

/// Where shaping again does not give what parley drew, nothing is set
/// apart: here parley drew the base and its joiner as the blank space glyph
/// alone (a ligature, say), while the second shaping drew the base's own
/// glyph and hid the joiner. Taking the second shaping's word would judge
/// the pair by glyph 9, which parley never drew.
#[test]
fn a_shaping_that_is_not_parleys_sets_nothing_apart() {
    let drawn = [unit(0..4, &[SPACE], 0)];
    let as_drawn = [unit(0..1, &[9], 0), unit(1..4, &[SPACE], 0)];
    let removed = vec![unit(0..4, &[9], 0)];
    assert_eq!(apart(&drawn, &as_drawn, removed, Some(SPACE), &mut 0), None);
}

/// Setting apart is linear in the run's clusters: a long line of letters,
/// each followed by a hidden joiner, steps over each unit of each tiling a
/// bounded number of times. A gather that searches from the run's start for
/// each unit steps over about n²/2 units, and took seconds on a
/// 100,000-character line (#3150). The steps are counted, not timed, so the
/// line can be short enough that a quadratic walk still fails in a second
/// in a debug build (10⁸ steps here, against a bound of 5 × 10⁴).
#[test]
fn setting_apart_is_linear_in_the_clusters() {
    const PAIRS: usize = 10_000;
    // Each pair is a letter (1 byte, glyph 9) and U+200D (3 bytes).
    let mut drawn = Vec::with_capacity(2 * PAIRS);
    let mut removed = Vec::with_capacity(PAIRS);
    for k in 0..PAIRS {
        let at = 4 * k;
        drawn.push(unit(at..at + 1, &[9], 0));
        drawn.push(unit(at + 1..at + 4, &[SPACE], 0));
        removed.push(unit(at..at + 4, &[9], 0));
    }
    let mut steps = 0;
    let units = apart(&drawn, &drawn, removed, Some(SPACE), &mut steps).expect("set apart");
    assert_eq!(units.len(), PAIRS);
    assert!(units.iter().all(|u| u.glyphs == [9] && u.hidden == 1));
    // Three walks: parley's tiling regrouped, the shaping walked once for
    // all removed units, and the removed units regrouped.
    let bound = 2 * PAIRS + 2 * PAIRS + PAIRS;
    assert!(steps <= bound, "{steps} steps, over {bound}");
}
