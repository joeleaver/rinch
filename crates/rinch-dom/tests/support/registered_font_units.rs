//! What `registered_font_units_3632_tests` and `parent_font_chains_3688_tests`
//! share: the document with the axis-test face and Inter registered, the
//! `@property` rules both use, and the measurement of a block's `--x` in `ex`
//! and `ch`. Each test binary turns Stylo's process-global preferences on for
//! itself (`doc`), under `PREFS`.

use parley::fontique::{Blob, FontInfoOverride, FontStyle, FontWidth};
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::DimensionValue;

const AXIS: &[u8] = include_bytes!("../../assets/fonts/axis-test/RinchAxisTest.ttf");
const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");

const PROPERTY: &str = "@property --x { syntax: '<length>'; inherits: false; initial-value: 0px; } \
                        div { height: 1px; }";

/// The second registered properties of #3646's tests: `--<kind>` and
/// `--<kind>2`, which a case's `--P` and `--Q` name. `.low` is a declaration of
/// lower precedence than the block's own style, `.lowfs` another.
const SECOND_PROPERTIES: &str = "\
    @property --num { syntax: '<number>'; inherits: false; initial-value: 0; } \
    @property --num2 { syntax: '<number>'; inherits: false; initial-value: 0; } \
    @property --sty { syntax: 'normal | italic'; inherits: false; initial-value: normal; } \
    @property --sty2 { syntax: 'normal | italic'; inherits: false; initial-value: normal; } \
    @property --ops { syntax: 'auto | none'; inherits: false; initial-value: auto; } \
    @property --ops2 { syntax: 'auto | none'; inherits: false; initial-value: auto; } \
    @property --y { syntax: '<length>'; inherits: false; initial-value: 0px; } \
    @property --a { syntax: '<length>'; inherits: false; initial-value: 0px; } \
    @property --b { syntax: '<length>'; inherits: false; initial-value: 0px; } \
    .low { font-weight: var(--num); } \
    .lowfs { font-size: var(--y); }";

/// Held by each test for its whole run. The preferences are read while
/// styles are computed as well as parsed, and every `RinchDocument::new`
/// turns them off again, so a test starting on another thread would turn
/// them off under one still computing.
pub static PREFS: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn doc() -> RinchDocument {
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

pub fn div(d: &mut RinchDocument, parent: NodeId, style: &str) -> NodeId {
    let b: NodeId = d.create_element("div");
    d.set_attribute(b, "style", style);
    d.append_child(parent, b);
    b
}

pub fn width(d: &RinchDocument, b: NodeId) -> f32 {
    match d.tree.get(b.0).unwrap().computed_style.width {
        DimensionValue::Length(px) => px,
        other => panic!("width computed to {other:?}"),
    }
}

/// Where a block's `--x` is declared: before its own style or after it.
/// Stylo visits custom properties in the reverse of their declaration order.
#[derive(Clone, Copy, Debug)]
pub enum Declared {
    XFirst,
    XLast,
}

/// The widths of a block styled `--x: 10<unit>; width: var(--x); {own}`
/// (`--x` declared where `order` says, the block given `class`, if any), of a
/// child of it styled `width: 10<unit>`, and the block's height where its
/// style sets one, in a parent styled `{parent}`: `(block, child, height)`
/// for `ex` and `ch`.
pub fn measured(
    parent: &str,
    own: &str,
    order: Declared,
    class: Option<&str>,
) -> [(f32, f32, Option<f32>); 2] {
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
    [0, 1].map(|i| {
        (
            width(&d, ids[i].0),
            width(&d, ids[i].1),
            height(&d, ids[i].0),
        )
    })
}

/// The block's height, `None` for `auto`.
fn height(d: &RinchDocument, b: NodeId) -> Option<f32> {
    match d.tree.get(b.0).unwrap().computed_style.height {
        DimensionValue::Length(px) => Some(px),
        DimensionValue::Auto => None,
        other => panic!("height computed to {other:?}"),
    }
}

pub const AXIS_20: &str = "font-family: AxisFace; font-size: 20px";

/// Within Chrome's 1/64px layout unit. Chrome's widths are written as it
/// reports them.
#[track_caller]
pub fn assert_chrome(case: &str, got: (f32, f32), chrome: (f64, f64)) {
    let near = |g: f32, c: f64| (f64::from(g) - c).abs() <= 0.02;
    assert!(
        near(got.0, chrome.0) && near(got.1, chrome.1),
        "{case}: (10ex, 10ch) got {got:?}, Chrome 159 {chrome:?}"
    );
}
