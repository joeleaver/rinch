//! css-transitions-1 §3's transitionability precondition (#3320): a pair of
//! values that cannot be interpolated starts no transition (item 1), and a
//! running transition retargeted to a value its current one cannot
//! interpolate with is cancelled (item 4.2). Either way the after-change
//! value stands at once, as browsers do without `transition-behavior:
//! allow-discrete`. Before, such a pair got a transition that held the
//! before-change value through its delay and idled through its duration.

use rinch_dom::computed_style::*;
use rinch_dom::transition::*;
use std::collections::HashMap;

fn width_spec(delay_ms: f64) -> Vec<TransitionSpec> {
    vec![TransitionSpec {
        property: TransitionProperty::Width,
        duration_ms: 200.0,
        delay_ms,
        timing: TimingFunction::Linear,
    }]
}

fn width_change(old: DimensionValue, new: DimensionValue) -> PropertyChange {
    PropertyChange {
        property: TransitionProperty::Width,
        old_value: AnimatableValue::Dimension(old),
        new_value: AnimatableValue::Dimension(new),
    }
}

#[test]
fn auto_against_a_length_starts_no_transition_even_with_a_delay() {
    let mut active = HashMap::new();
    let changes = [width_change(
        DimensionValue::Auto,
        DimensionValue::Length(100.0),
    )];
    let transitioning = start_transitions(&mut active, &width_spec(100.0), &changes, 1000.0);
    assert!(transitioning.is_empty(), "{transitioning:?}");
    assert!(active.is_empty());
}

#[test]
fn an_interpolable_pair_still_starts_one() {
    let mut active = HashMap::new();
    let changes = [width_change(
        DimensionValue::Length(10.0),
        DimensionValue::Length(100.0),
    )];
    let transitioning = start_transitions(&mut active, &width_spec(100.0), &changes, 1000.0);
    assert_eq!(transitioning, [TransitionProperty::Width]);
}

#[test]
fn a_running_transition_retargeted_to_auto_is_cancelled() {
    let mut active = HashMap::new();
    let specs = width_spec(0.0);
    let start = [width_change(
        DimensionValue::Length(10.0),
        DimensionValue::Length(100.0),
    )];
    start_transitions(&mut active, &specs, &start, 1000.0);
    let retarget = [width_change(
        DimensionValue::Length(55.0),
        DimensionValue::Auto,
    )];
    let transitioning = start_transitions(&mut active, &specs, &retarget, 1100.0);
    assert!(transitioning.is_empty(), "{transitioning:?}");
    assert!(active.is_empty());
}

#[test]
fn transitionable_is_whether_the_pair_interpolates() {
    let len = |v| AnimatableValue::Dimension(DimensionValue::Length(v));
    assert!(len(1.0).transitionable(&len(2.0)));
    assert!(!len(1.0).transitionable(&AnimatableValue::Dimension(DimensionValue::Auto)));
    // `visibility` interpolates by its own rule, so it is transitionable.
    assert!(
        AnimatableValue::Visibility(VisibilityValue::Visible)
            .transitionable(&AnimatableValue::Visibility(VisibilityValue::Hidden))
    );
}
