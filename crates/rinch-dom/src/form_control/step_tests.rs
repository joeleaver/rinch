//! The numbers of range and number inputs, against what Chrome answers.

use super::{StepKey, StepRange, format_number, parse_number};
use crate::RinchDocument;
use rinch_core::dom::DomTree;

/// The `StepRange` of an `<input>` with `attrs`.
fn range_of(attrs: &str) -> StepRange {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    doc.set_inner_html(body, &format!("<input id=i {attrs}>"));
    let i = doc.query_selector("#i").expect("#i").0;
    StepRange::of(doc.tree.get(i).expect("live")).expect("a numeric input")
}

#[test]
fn numbers_parse_as_html_reads_them() {
    assert_eq!(parse_number("1.25"), Some((1.25, 2)));
    assert_eq!(parse_number(".5"), Some((0.5, 1)));
    assert_eq!(parse_number("-.5"), Some((-0.5, 1)));
    assert_eq!(parse_number("5e-3"), Some((0.005, 3)));
    assert_eq!(parse_number("1E2"), Some((100.0, 0)));
    assert_eq!(parse_number("-0"), Some((0.0, 0)));
    for bad in [
        "", "-", "1.", "+1", " 1", "1 ", "inf", "NaN", "0x10", "1e", "e5", "1e999",
    ] {
        assert_eq!(parse_number(bad), None, "{bad:?}");
    }
    assert_eq!(format_number(3.0), "3");
    assert_eq!(format_number(-0.0), "0");
    assert_eq!(format_number(0.3), "0.3");
}

#[test]
fn only_range_and_number_inputs_have_numbers() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    doc.set_inner_html(
        body,
        "<input id=t><input id=c type=checkbox><div id=d></div>",
    );
    for sel in ["#t", "#c", "#d"] {
        let n = doc.query_selector(sel).expect(sel).0;
        assert_eq!(StepRange::of(doc.tree.get(n).expect("live")), None, "{sel}");
    }
    assert_eq!(
        range_of("type=RANGE").max,
        Some(100.0),
        "the type in any case"
    );
}

#[test]
fn a_range_value_is_clamped_onto_its_step() {
    let r = range_of("type=range");
    assert_eq!(r.range_value(None), 50.0, "the middle by default");
    assert_eq!(r.range_value(Some("33.3")), 33.0);
    assert_eq!(r.range_value(Some("33.5")), 34.0, "a tie goes up");
    assert_eq!(r.range_value(Some("150")), 100.0);
    assert_eq!(r.range_value(Some("-5")), 0.0);
    assert_eq!(r.range_value(Some("junk")), 50.0);
    let r = range_of("type=range min=0 max=10 step=3");
    assert_eq!(r.range_value(None), 6.0, "5 onto the step");
    assert_eq!(
        r.range_value(Some("10")),
        9.0,
        "the last step under the maximum"
    );
    let r = range_of("type=range min=10 max=5");
    assert_eq!(
        (r.min, r.max),
        (Some(10.0), Some(10.0)),
        "max below min is min"
    );
    let r = range_of("type=range min=0 max=1 step=0.1 value=0.25");
    assert_eq!(r.range_value(Some("0.25")), 0.3);
    let r = range_of("type=range step=any");
    assert_eq!(r.range_value(Some("12.345")), 12.345);
    let r = range_of("type=range step=-2");
    assert_eq!(
        r.step,
        Some(1.0),
        "a step that is not positive is the default"
    );
}

#[test]
fn keys_step_a_range() {
    let r = range_of("type=range");
    use StepKey::*;
    let key = |k, rtl| r.range_key(50.0, k, rtl);
    assert_eq!(key(Up, false), Some(51.0));
    assert_eq!(key(Right, false), Some(51.0));
    assert_eq!(key(Down, false), Some(49.0));
    assert_eq!(key(Left, false), Some(49.0));
    assert_eq!(key(Right, true), Some(49.0), "right to left");
    assert_eq!(key(Left, true), Some(51.0));
    assert_eq!(key(PageUp, false), Some(60.0), "a tenth of the range");
    assert_eq!(key(PageDown, false), Some(40.0));
    assert_eq!(key(Home, false), Some(0.0));
    assert_eq!(key(End, false), Some(100.0));
    assert_eq!(
        r.range_key(100.0, Up, false),
        Some(100.0),
        "held at the maximum"
    );
    let r = range_of("type=range min=0 max=1 step=0.1");
    assert_eq!(
        r.range_key(0.2, Up, false),
        Some(0.3),
        "decimal, not 0.30000000000000004"
    );
    assert_eq!(
        r.range_key(0.2, PageUp, false),
        Some(0.3),
        "a step beats a smaller tenth"
    );
    let r = range_of("type=range min=0 max=1 step=any");
    assert_eq!(
        r.range_key(0.5, Up, false),
        Some(0.51),
        "a hundredth for any"
    );
    let r = range_of("type=range min=0 max=10 step=30");
    assert_eq!(
        r.range_key(0.0, PageUp, false),
        Some(0.0),
        "no step fits above"
    );
}

#[test]
fn arrows_spin_a_number() {
    let n = range_of("type=number");
    assert_eq!(
        n.number_step("", 1),
        Some(1.0),
        "an empty field steps from 0"
    );
    assert_eq!(n.number_step("", -1), Some(-1.0));
    assert_eq!(n.number_step("7", 1), Some(8.0));
    assert_eq!(n.number_step("abc", 1), Some(1.0));
    let n = range_of("type=number min=5");
    assert_eq!(n.number_step("", 1), Some(5.0), "into the range from below");
    assert_eq!(
        n.number_step("2", -1),
        None,
        "below the minimum, down does nothing"
    );
    assert_eq!(
        n.number_step("2", 1),
        Some(5.0),
        "and up goes to the minimum"
    );
    let n = range_of("type=number max=10");
    assert_eq!(n.number_step("10", 1), None);
    assert_eq!(n.number_step("12", -1), Some(10.0));
    assert_eq!(n.number_step("9.5", 1), Some(10.0));
    // Blink's own examples: off the step, the first move snaps to it.
    let n = range_of("type=number min=-100 step=3");
    assert_eq!(n.number_step("3", 1), Some(5.0));
    assert_eq!(n.number_step("3", -1), Some(2.0));
    assert_eq!(n.number_step("", 1), Some(2.0), "the aligned value above 0");
    let n = range_of("type=number step=0.1");
    assert_eq!(n.number_step("0.2", 1), Some(0.3));
    assert_eq!(n.number_step("1.25", -1), Some(1.2), "snapped down");
    let n = range_of("type=number value=0.5");
    assert_eq!(
        n.number_step("0.5", 1),
        Some(1.5),
        "counted from the value attribute"
    );
    let n = range_of("type=number step=any");
    assert_eq!(n.number_step("0.25", 1), Some(1.25), "any steps by 1");
    let n = range_of("type=number min=10 max=5");
    // Blink goes to the minimum from below before it notices the range
    // is empty, and steps no further.
    assert_eq!(n.number_step("7", 1), Some(10.0));
    assert_eq!(n.number_step("12", 1), None, "an empty range");
}
