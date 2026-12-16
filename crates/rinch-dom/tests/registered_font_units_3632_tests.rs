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

use parley::fontique::{Blob, FontInfoOverride};
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::DimensionValue;

const AXIS: &[u8] = include_bytes!("../assets/fonts/axis-test/RinchAxisTest.ttf");
const INTER: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");

const PROPERTY: &str = "@property --x { syntax: '<length>'; inherits: false; initial-value: 0px; } \
                        div { height: 1px; }";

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
    d.load_css(PROPERTY);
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
    let _prefs = PREFS.lock().unwrap_or_else(|e| e.into_inner());
    let mut d = doc();
    let body = d.body();
    let mut ids = Vec::new();
    for unit in ["ex", "ch"] {
        let p = div(&mut d, body, &format!("height: auto; {parent}"));
        let b = div(
            &mut d,
            p,
            &format!("height: auto; --x: 10{unit}; width: var(--x); {own}"),
        );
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
