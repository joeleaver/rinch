//! **A program of its own**: it turns `@property` and typed `calc()`
//! arithmetic on, and Stylo's preferences are process-global, so a test of
//! another module running beside it would parse its CSS with syntax it never
//! asked for (rinch holds `layout.css.properties-and-values.enabled` and
//! `layout.css.calc-typed-arithmetic.enabled` off, `dom_impl::set_stylo_prefs`).
//!
//! #3632: a registered custom property whose value uses `ex` or `ch` is
//! computed against the first available font, and so must see the element's
//! own font properties, as an ordinary longhand does (#3463). Stylo applied
//! only `font-size` (and, through its dependencies, `font-family`) before
//! computing one, so `--x: 10ex` beside `font-optical-sizing: none` or a
//! `font-variation-settings` read the face at the inherited optical size and
//! axes. rinch's Stylo fork applies every prioritary property the first
//! available font depends on first (`ensure_first_available_font`).
//!
//! The face is the generated "Rinch Axis Test" (`assets/fonts/axis-test`, see
//! `tests/it/text_and_fonts/font_metric_units_opsz_3449_tests.rs`). Expected
//! widths are Chrome 159.0.8154.58's (Linux, headless): the faces loaded with
//! `@font-face`, `@property --x { syntax: "<length>"; inherits: false;
//! initial-value: 0px }`, a parent styled `font-family: AxisFace; font-size:
//! 20px` (or as noted) and in it a block styled `--x: 10ex; width: var(--x);
//! <own style>` (or `10ch`), its width read with `getBoundingClientRect`:
//!
//! | own style | `10ex` | `10ch` |
//! |---|---|---|
//! | `font-optical-sizing: none` | 100 | 80 |
//! | `font-variation-settings: "opsz" 72` | 140 | 160 |
//! | `font-variation-settings: "wght" 900` | 107.59375 | 135 |
//! | `font-size: 40px` | 240 | 240 |
//! | `font-family: AxisFace`, parent `font-family: InterT` | 107.59375 | 94.984375 |
//! | `font-family: InterT` | 109.171875 | 126.171875 |
//! | `font-variation-settings: "opsz" calc(var(--x) / 1px)` | 107.59375 | 94.984375 |
//! | `font-size: var(--x)` | 0 | 0 |
//!
//! `InterT` is the bundled Inter (`assets/fonts/Inter-Regular.ttf`). In the
//! second-to-last row the axes reference the property being computed: Chrome
//! computes `--x` against the inherited axes (the `auto` answer), and then
//! the axes against `--x`, `"opsz" 107.6`, which a child's `width: 10ex`
//! reads clamped to 72 (140; `10ch` 159.984375). The last row is a cycle
//! (css-properties-values-api's edge from a font-relative unit to
//! `font-size`): `--x` takes its initial value.
//!
//! #3646: a font property may reference a *second* registered property
//! (`font-weight: var(--num)`). Chrome resolves that property before `--x`,
//! whatever order they are declared in, and postpones the font property only
//! when the second property depends on `--x` itself. The fork postponed it
//! whenever the second property was not resolved yet, which depended on the
//! order Stylo visited the custom properties in (the reverse of the
//! declarations', so a chain declared after `--x` was visited first); it now
//! resolves those references first, at the `FontUnits` node of its cycle
//! traversal, unless they may lead back to it. The tables are by the tests.

use parley::fontique::{Blob, FontInfoOverride, FontStyle, FontWidth};
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::DimensionValue;

const AXIS: &[u8] = include_bytes!("../assets/fonts/axis-test/RinchAxisTest.ttf");
const INTER: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");

const PROPERTY: &str = "@property --x { syntax: '<length>'; inherits: false; initial-value: 0px; } \
                        div { height: 1px; }";

/// The second registered properties of #3646's tests: `--<kind>` and
/// `--<kind>2`, which a case's `--P` and `--Q` name. `.low` is a declaration of
/// lower precedence than the block's own style.
const SECOND_PROPERTIES: &str = "\
    @property --num { syntax: '<number>'; inherits: false; initial-value: 0; } \
    @property --num2 { syntax: '<number>'; inherits: false; initial-value: 0; } \
    @property --sty { syntax: 'normal | italic'; inherits: false; initial-value: normal; } \
    @property --sty2 { syntax: 'normal | italic'; inherits: false; initial-value: normal; } \
    @property --ops { syntax: 'auto | none'; inherits: false; initial-value: auto; } \
    @property --ops2 { syntax: 'auto | none'; inherits: false; initial-value: auto; } \
    @property --y { syntax: '<length>'; inherits: false; initial-value: 0px; } \
    @property --a { syntax: '<length>'; inherits: false; initial-value: 0px; } \
    .low { font-weight: var(--num); }";

/// Held by each test for its whole run. The preferences are read while
/// styles are computed as well as parsed, and every `RinchDocument::new`
/// turns them off again, so a test starting on another thread would turn
/// them off under one still computing.
static PREFS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn doc() -> RinchDocument {
    let mut d = RinchDocument::new();
    // After `new`, which holds the preference off, and before any CSS is
    // parsed. The caller holds `PREFS` until it has read its results.
    stylo_static_prefs::set_pref!("layout.css.properties-and-values.enabled", true);
    // `calc(var(--x) / 1px)`, a length divided down to a number.
    stylo_static_prefs::set_pref!("layout.css.calc-typed-arithmetic.enabled", true);
    for (bytes, family) in [(AXIS, "AxisFace"), (INTER, "InterT")] {
        d.font_cx.collection.register_fonts(
            Blob::new(std::sync::Arc::new(bytes)),
            Some(FontInfoOverride {
                family_name: Some(family),
                ..Default::default()
            }),
        );
    }
    // "Pair": the axis face, and Inter as its italic, so `font-style` picks a
    // face with other metrics (Chrome: `@font-face` rules with those styles).
    for (bytes, style) in [(AXIS, FontStyle::Normal), (INTER, FontStyle::Italic)] {
        d.font_cx.collection.register_fonts(
            Blob::new(std::sync::Arc::new(bytes)),
            Some(FontInfoOverride {
                family_name: Some("Pair"),
                style: Some(style),
                ..Default::default()
            }),
        );
    }
    // "Wide": the axis face at `100%`, and Inter as its condensed face, so
    // `font-stretch` picks a face with other metrics (#3687).
    for (bytes, width) in [(AXIS, FontWidth::NORMAL), (INTER, FontWidth::CONDENSED)] {
        d.font_cx.collection.register_fonts(
            Blob::new(std::sync::Arc::new(bytes)),
            Some(FontInfoOverride {
                family_name: Some("Wide"),
                width: Some(width),
                ..Default::default()
            }),
        );
    }
    d.load_css(PROPERTY);
    d.load_css(SECOND_PROPERTIES);
    let body = d.body();
    d.set_attribute(body, "style", "margin: 0");
    d
}

fn div(d: &mut RinchDocument, parent: NodeId, style: &str) -> NodeId {
    let b: NodeId = d.create_element("div");
    d.set_attribute(b, "style", style);
    d.append_child(parent, b);
    b
}

fn width(d: &RinchDocument, b: NodeId) -> f32 {
    match d.tree.get(b.0).unwrap().computed_style.width {
        DimensionValue::Length(px) => px,
        other => panic!("width computed to {other:?}"),
    }
}

/// The widths of a block styled `--x: 10<unit>; width: var(--x); {own}`
/// and of a child of it styled `width: 10<unit>`, for `ex` and `ch`, in a
/// parent styled `{parent}`.
fn registered(parent: &str, own: &str) -> [(f32, f32); 2] {
    registered_in(parent, own, Declared::XFirst, None)
}

/// Where a block's `--x` is declared: before its own style or after it.
/// Stylo visits custom properties in the reverse of their declaration order.
#[derive(Clone, Copy, Debug)]
enum Declared {
    XFirst,
    XLast,
}

/// [`registered`], with `--x` declared where `order` says and the block
/// given `class`, if any.
fn registered_in(parent: &str, own: &str, order: Declared, class: Option<&str>) -> [(f32, f32); 2] {
    let _prefs = PREFS.lock().unwrap_or_else(|e| e.into_inner());
    let mut d = doc();
    let body = d.body();
    let mut ids = Vec::new();
    for unit in ["ex", "ch"] {
        let p = div(&mut d, body, &format!("height: auto; {parent}"));
        let x = format!("--x: 10{unit}; width: var(--x)");
        let style = match order {
            Declared::XFirst => format!("height: auto; {x}; {own}"),
            Declared::XLast => format!("height: auto; {own}; {x}"),
        };
        let b = div(&mut d, p, &style);
        if let Some(class) = class {
            d.set_attribute(b, "class", class);
        }
        let c = div(&mut d, b, &format!("width: 10{unit}"));
        ids.push((b, c));
    }
    d.resolve_layout(800.0, 600.0);
    [0, 1].map(|i| (width(&d, ids[i].0), width(&d, ids[i].1)))
}

const AXIS_20: &str = "font-family: AxisFace; font-size: 20px";

/// Within Chrome's 1/64px layout unit. Chrome's widths are written as it
/// reports them.
#[track_caller]
fn assert_chrome(case: &str, got: (f32, f32), chrome: (f64, f64)) {
    let near = |g: f32, c: f64| (f64::from(g) - c).abs() <= 0.02;
    assert!(
        near(got.0, chrome.0) && near(got.1, chrome.1),
        "{case}: (10ex, 10ch) got {got:?}, Chrome 159 {chrome:?}"
    );
}

fn own(case: &str, parent: &str, style: &str, chrome: (f64, f64)) {
    let [ex, ch] = registered(parent, style);
    assert_chrome(case, (ex.0, ch.0), chrome);
}

#[test]
fn a_registered_property_reads_the_elements_own_axes_and_font() {
    // Before the fork applied the axes first, each of the first three read
    // the face at the parent's `auto` optical size: (107.59375, 94.984375).
    own(
        "optical sizing none",
        AXIS_20,
        "font-optical-sizing: none",
        (100.0, 80.0),
    );
    own(
        "opsz 72",
        AXIS_20,
        "font-variation-settings: 'opsz' 72",
        (140.0, 160.0),
    );
    own(
        "wght 900",
        AXIS_20,
        "font-variation-settings: 'wght' 900",
        (107.59375, 135.0),
    );
    own("40px", AXIS_20, "font-size: 40px", (240.0, 240.0));
    own(
        "own AxisFace",
        "font-family: InterT; font-size: 20px",
        "font-family: AxisFace",
        (107.59375, 94.984375),
    );
    own(
        "own InterT",
        AXIS_20,
        "font-family: InterT",
        (109.171875, 126.171875),
    );
}

/// Axes that reference the property being computed are applied after it:
/// it reads the inherited axes, and they read it, as in Chrome. Applying
/// them first would substitute a value not computed yet, leaving the axes
/// at the parent's for good, and the child at the `auto` widths.
#[test]
fn axes_referencing_the_property_are_applied_after_it() {
    let [ex, ch] = registered(
        AXIS_20,
        "font-variation-settings: 'opsz' calc(var(--x) / 1px)",
    );
    assert_chrome("own", (ex.0, ch.0), (107.59375, 94.984375));
    assert_chrome("child", (ex.1, ch.1), (140.0, 159.984375));
}

#[test]
fn font_size_referencing_the_property_is_a_cycle() {
    let [ex, ch] = registered(AXIS_20, "font-size: var(--x)");
    assert_chrome("own", (ex.0, ch.0), (0.0, 0.0));
}

// #3646. Expected widths are Chrome 159.0.8154.58's, measured as above with
// `SECOND_PROPERTIES` registered, in a parent styled `font-family: Pair;
// font-size: 20px` (`AxisFace` where noted), `Pair` being `@font-face` rules
// for the axis face (`font-weight: 100 900`) and for Inter as its italic.
// Chrome's answers do not depend on the order of the declarations.
//
// | own style | `10ex` | `10ch` |
// |---|---|---|
// | `--num2: 900; --num: var(--num2); font-weight: var(--num)` | 107.59375 | 135 |
// | `--sty2: italic; --sty: var(--sty2); font-style: var(--sty)` | 109.171875 | 126.171875 |
// | `--num2: 900; --num: var(--num2); font-variation-settings: "wght" var(--num)` (AxisFace) | 107.59375 | 135 |
// | `--ops2: none; --ops: var(--ops2); font-optical-sizing: var(--ops)` (AxisFace) | 100 | 80 |
// | `--num: 900; font-weight: var(--num, calc(var(--x) / 1px * 8))` | 107.59375 | 135 |
// | `--num: calc(var(--x) / 1px * 8); font-weight: 900`, class `low` | 107.59375 | 135 |
// | `--num2: 75; --num: var(--num2); font-stretch: calc(var(--num) * 1%)` (Wide) | 109.171875 | 126.171875 |
// | `--num2: 0.6; --num: var(--num2); font-size-adjust: var(--num)` (AxisFace) | 119.9375 | 107.578125 |
//
// `Wide` is `@font-face` rules for the axis face at `font-stretch: 100%` and
// Inter at `75%` (#3687). Without the references, `font-stretch: 75%` and
// `font-size-adjust: 0.6` give the same widths, and a child's `width: 10ex`
// (`10ch`) the same as the block's.
//
// Not here, because nothing a registered `ex`/`ch` reads in rinch moves with
// them: `writing-mode` and `text-orientation`, as Stylo's servo build never
// makes text upright and rinch has no vertical metrics (Chrome: `10ch` is
// 200, `1em`, in upright vertical text).

const PAIR_20: &str = "font-family: Pair; font-size: 20px";

/// `own` in both orders, in a parent styled `parent`, `class` on the block.
fn both_orders(case: &str, parent: &str, own: &str, class: Option<&str>, chrome: (f64, f64)) {
    for order in [Declared::XFirst, Declared::XLast] {
        let [ex, ch] = registered_in(parent, own, order, class);
        assert_chrome(&format!("{case}, {order:?}"), (ex.0, ch.0), chrome);
    }
}

/// A font property that references a registered property, itself through a
/// second one (a value with no references is computed as it is cascaded, so
/// only a chain is still unresolved when `--x` is): resolved first in either
/// order. Before the fork resolved the references first, `--x` declared last
/// read the inherited values: (107.59375, 94.984375) in every case.
#[test]
fn a_font_property_referencing_a_second_registered_property_is_applied_first() {
    both_orders(
        "font-weight",
        PAIR_20,
        "--num2: 900; --num: var(--num2); font-weight: var(--num)",
        None,
        (107.59375, 135.0),
    );
    both_orders(
        "font-style",
        PAIR_20,
        "--sty2: italic; --sty: var(--sty2); font-style: var(--sty)",
        None,
        (109.171875, 126.171875),
    );
    both_orders(
        "font-variation-settings",
        AXIS_20,
        "--num2: 900; --num: var(--num2); font-variation-settings: 'wght' var(--num)",
        None,
        (107.59375, 135.0),
    );
    both_orders(
        "font-optical-sizing",
        AXIS_20,
        "--ops2: none; --ops: var(--ops2); font-optical-sizing: var(--ops)",
        None,
        (100.0, 80.0),
    );
}

/// `font-stretch` and `font-size-adjust` (#3687), which rinch's font metrics
/// read since #3687, in both orders, plain and through a second registered
/// property.
#[test]
fn font_width_and_size_adjust_are_applied_first() {
    const WIDE_20: &str = "font-family: Wide; font-size: 20px";
    both_orders(
        "font-stretch",
        WIDE_20,
        "font-stretch: 75%",
        None,
        (109.171875, 126.171875),
    );
    both_orders(
        "font-stretch chain",
        WIDE_20,
        "--num2: 75; --num: var(--num2); font-stretch: calc(var(--num) * 1%)",
        None,
        (109.171875, 126.171875),
    );
    both_orders(
        "font-size-adjust",
        AXIS_20,
        "font-size-adjust: 0.6",
        None,
        (119.9375, 107.578125),
    );
    both_orders(
        "font-size-adjust chain",
        AXIS_20,
        "--num2: 0.6; --num: var(--num2); font-size-adjust: var(--num)",
        None,
        (119.9375, 107.578125),
    );
}

/// A fallback that would lead back to `--x` but is not used is no cycle.
#[test]
fn an_unused_fallback_is_not_a_cycle() {
    both_orders(
        "unused fallback",
        PAIR_20,
        "--num: 900; font-weight: var(--num, calc(var(--x) / 1px * 8))",
        None,
        (107.59375, 135.0),
    );
}

/// `--num` depends on `--x`, so the weight that references it is postponed:
/// `--x` reads the inherited weight, the weight then reads `--x` (8 times
/// `10ex` or `10ch` in px: 860.75, 759.875), and a child's `10ch` reads that.
/// Chrome 159: `--x` (107.59375, 94.984375), the child (107.59375, 123.796875).
///
/// With a registered `--y: 1lh` beside it as well (Chrome's answer is the
/// same, and `--y` is 20px): line-height depends on the weight, and applying it
/// for `--y` used to apply the postponed weight with `--num` not resolved yet,
/// when `--y` was resolved before `--x`. The child then read the inherited
/// weight: (107.59375, 94.984375).
#[test]
fn a_second_property_depending_on_the_first_postpones_the_font_property() {
    let cycle = "--num: calc(var(--x) / 1px * 8); font-weight: var(--num)";
    for own in [
        cycle.to_owned(),
        format!("--y: 1lh; {cycle}"),
        format!("{cycle}; --y: 1lh"),
    ] {
        for order in [Declared::XFirst, Declared::XLast] {
            let [ex, ch] = registered_in(PAIR_20, &own, order, None);
            let case = format!("{own:?}, {order:?}");
            assert_chrome(
                &format!("{case}, own"),
                (ex.0, ch.0),
                (107.59375, 94.984375),
            );
            assert_chrome(
                &format!("{case}, child"),
                (ex.1, ch.1),
                (107.59375, 123.796875),
            );
        }
    }
}

/// `--y: 1lh` with `line-height: 2ch`, the weight postponed as above: the
/// weight is applied before line-height all the same, once `--num` is
/// resolved, and `--y` reads the line-height of the final weight. Chrome 159:
/// `--y` 26.359375 (`10ex`) and 24.75 (`10ch`, 2ch at weights 860.75 and
/// 759.75). Keeping the postponed weight out of line-height's dependencies
/// without resolving it first computes line-height at the inherited weight
/// (`--y` 19px) when `--y` is resolved first. Beside a font-size cycle
/// (`--a: 1em; font-size: var(--a)`, font-size then inherited) Chrome's answer
/// is the same.
#[test]
fn line_height_is_applied_after_a_postponed_font_property() {
    let _prefs = PREFS.lock().unwrap_or_else(|e| e.into_inner());
    let cycle = "--num: calc(var(--x) / 1px * 8); font-weight: var(--num); \
                 line-height: 2ch; height: var(--y)";
    let size_cycle = "--a: 1em; font-size: var(--a)";
    for own in [
        format!("--y: 1lh; {cycle}"),
        format!("{cycle}; --y: 1lh"),
        format!("{size_cycle}; --y: 1lh; {cycle}"),
        format!("{cycle}; --y: 1lh; {size_cycle}"),
    ] {
        for order in [Declared::XFirst, Declared::XLast] {
            let mut d = doc();
            let body = d.body();
            let mut ids = Vec::new();
            for unit in ["ex", "ch"] {
                let p = div(&mut d, body, &format!("height: auto; {PAIR_20}"));
                let x = format!("--x: 10{unit}; width: var(--x)");
                let style = match order {
                    Declared::XFirst => format!("{x}; {own}"),
                    Declared::XLast => format!("{own}; {x}"),
                };
                ids.push(div(&mut d, p, &style));
            }
            d.resolve_layout(800.0, 600.0);
            let y = |b: NodeId| match d.tree.get(b.0).unwrap().computed_style.height {
                DimensionValue::Length(px) => px,
                other => panic!("height computed to {other:?}"),
            };
            assert_chrome(
                &format!("--y, {own:?}, {order:?}"),
                (y(ids[0]), y(ids[1])),
                (26.359375, 24.75),
            );
        }
    }
}

/// The winning declaration decides: `.low`'s `font-weight: var(--num)`, which
/// would be postponed, is overridden by the block's own `font-weight: 900`.
/// The fork used to postpone the weight for it all the same: (107.59375,
/// 94.984375).
#[test]
fn an_overridden_declaration_does_not_postpone_the_winning_one() {
    both_orders(
        "overridden",
        PAIR_20,
        "--num: calc(var(--x) / 1px * 8); font-weight: 900",
        Some("low"),
        (107.59375, 135.0),
    );
}
