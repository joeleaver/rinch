//! **A program of its own**, as `registered_font_units_3632_tests` is: it
//! turns `@property` and typed `calc()` arithmetic on, and Stylo's
//! preferences are process-global.
//!
//! #3688: a custom property that a font property other than font-size reaches
//! from its winning declaration (`font-weight: var(--num)`, `--num` reading
//! `--y: 2lh`) is resolved against the parent's font and line-height, before
//! any other custom property, and keeps that value wherever it is read; the
//! font property is then applied before a `--x: 10ch` that reads it. Chrome
//! applies the font properties together and builds the font after them. The
//! fork (after #3646) postponed such a font property past the custom
//! properties whenever its chain held a font-relative unit. Its
//! `resolve_font_property_chains` now resolves those chains first. The face,
//! the harness and the Chrome version are `registered_font_units_3632_tests`'s;
//! a block's height, where a case reads a custom property into it, is
//! Chrome's `getBoundingClientRect` height too.

#[path = "support/registered_font_units.rs"]
mod support;

use support::*;

/// Chrome's `(10ex, 10ch)` widths.
type Widths = (f64, f64);

/// A case's name, the parent's style, the block's own, and Chrome's widths of
/// the block and of its child, and `--y` (read as the block's height) where
/// the case reads it.
type ChainCase<'a> = (&'a str, &'a str, String, Widths, Widths, Option<f64>);

/// #3688: a custom property that a font property other than font-size reaches
/// (`font-weight: var(--num)`, `--num` reading `--y`) reads the parent's font
/// and line-height, in every font-relative unit, and keeps that value wherever
/// it is read. Chrome applies the font properties together and builds the
/// font after them, so what it resolves for one of them sees the inherited
/// font. The font property is then applied before `--x`, which reads it.
///
/// The fork used to postpone such a property past the custom properties
/// whenever its chain held a font-relative unit, so `--x` read the inherited
/// weight in the first five cases (`10ch` 94.984375, or 240 at 40px), in one
/// declaration order or both, and `--x` itself, in the chain, read the
/// element's own font-size (240, 240).
///
/// Chrome 159 (`--y` as `getComputedStyle` gives it; the test reads it as the
/// block's height), the parent `line-height: 20px` unless noted:
///
/// | own style (`--x` and `width` aside) | `--x` `10ex`, `10ch` | child | `--y` |
/// |---|---|---|---|
/// | `--y: 2lh; --num: calc(var(--y) / 1px * 20); font-weight: var(--num); line-height: 30px` | 107.59375, 127 | 107.59375, 126.984375 | 40px |
/// | the same, `font-size: 40px` | 240, 304 | 240, 303.984375 | 40px |
/// | `2lh` without the line-height, `font-size: 40px`, parent `line-height: 24px` | 240, 320 | 240, 319.984375 | 48px |
/// | `--y: calc(1lh + 1ex)` (`* 20`), `line-height: 30px` | 107.59375, 112.1875 | the same | 30.76px |
/// | `--y: 1em; --num: calc(var(--y) / 1px * 40)`, `font-size: 40px` | 240, 304 | 240, 303.984375 | 20px |
/// | `--y: 1ex` (`* 80`), `font-size: 40px` | 240, 313.59375 | the same | 10.76px |
/// | the same in `font-variation-settings: "wght" var(--num)` | 240, 313.59375 | the same | 10.76px |
/// | `--num: calc(var(--x) / 1px * 8)`, `font-size: 40px` | 107.59375, 94.984375 | 240, 297.59375 | |
///
/// `ex` does not move with this face's weight (it does with its optical
/// size, which follows the font-size), `ch` does. Without the parent's
/// `line-height: 20px`, `lh` reads 0 against `normal` in rinch (servo's
/// `Device::calc_line_height` leaves `normal` at 0; #3695), where Chrome reads
/// the same 20px.
#[test]
fn a_font_propertys_chain_reads_the_parents_font() {
    let lh_20 = format!("{AXIS_20}; line-height: 20px");
    let lh_24 = format!("{AXIS_20}; line-height: 24px");
    let lh = "--y: 2lh; --num: calc(var(--y) / 1px * 20); font-weight: var(--num); \
              height: var(--y)";
    let ex = "--y: 1ex; --num: calc(var(--y) / 1px * 80); height: var(--y); font-size: 40px";
    let cases: [ChainCase; 8] = [
        (
            "2lh",
            &lh_20,
            format!("{lh}; line-height: 30px"),
            (107.59375, 127.0),
            (107.59375, 126.984375),
            Some(40.0),
        ),
        (
            "2lh, font-size",
            &lh_20,
            format!("{lh}; line-height: 30px; font-size: 40px"),
            (240.0, 304.0),
            (240.0, 303.984375),
            Some(40.0),
        ),
        (
            "2lh, parent line-height 24px",
            &lh_24,
            format!("{lh}; font-size: 40px"),
            (240.0, 320.0),
            (240.0, 319.984375),
            Some(48.0),
        ),
        (
            "lh and ex",
            &lh_20,
            "--y: calc(1lh + 1ex); --num: calc(var(--y) / 1px * 20); font-weight: var(--num); \
             line-height: 30px; height: var(--y)"
                .to_owned(),
            (107.59375, 112.1875),
            (107.59375, 112.1875),
            Some(30.76),
        ),
        (
            "em",
            AXIS_20,
            "--y: 1em; --num: calc(var(--y) / 1px * 40); font-weight: var(--num); \
             font-size: 40px; height: var(--y)"
                .to_owned(),
            (240.0, 304.0),
            (240.0, 303.984375),
            Some(20.0),
        ),
        (
            "ex",
            AXIS_20,
            format!("{ex}; font-weight: var(--num)"),
            (240.0, 313.59375),
            (240.0, 313.59375),
            Some(10.76),
        ),
        (
            "ex, axes",
            AXIS_20,
            format!("{ex}; font-variation-settings: 'wght' var(--num)"),
            (240.0, 313.59375),
            (240.0, 313.59375),
            Some(10.76),
        ),
        (
            "--x in the chain",
            AXIS_20,
            "--num: calc(var(--x) / 1px * 8); font-weight: var(--num); font-size: 40px".to_owned(),
            (107.59375, 94.984375),
            (240.0, 297.59375),
            None,
        ),
    ];
    for (case, parent, own, chrome, child, y) in cases {
        for order in [Declared::XFirst, Declared::XLast] {
            let [e, c] = measured(parent, &own, order, None);
            assert_chrome(&format!("{case}, {order:?}, own"), (e.0, c.0), chrome);
            assert_chrome(&format!("{case}, {order:?}, child"), (e.1, c.1), child);
            if let Some(y) = y {
                let got = (e.2.expect("--y's height"), c.2.expect("--y's height"));
                assert_chrome(&format!("{case}, {order:?}, --y"), got, (y, y));
            }
        }
    }
}

/// Only what a font property actually reaches reads the parent's font. Chrome
/// 159, `--y` read as the block's height:
///
/// - An unused fallback: `font-weight: var(--num2, calc(var(--y) / 1px * 80))`
///   with `--num2: 900`, `--y: 1ex`, `font-size: 40px`: `--y` 24px (the
///   element's own `1ex`), the weight 900, `--x` (240, 320).
/// - A custom property font-size reaches as well is in font-size's cycle:
///   `--y: 1ex; font-size: calc(var(--y) * 3)` beside the weight: `--y` 0px
///   (its initial value), font-size inherited, the weight 400 (`0 * 80` is no
///   weight): `--x` (107.59375, 94.984375).
/// - One line-height reaches as well is not: `--y: 1lh; line-height: var(--y)`
///   beside the weight, parent `line-height: 20px`: `--y` 20px (the parent's
///   line-height), the line-height 20px, the weight 400: `--x` (107.59375,
///   94.984375); the same beside `--a: 1em; font-size: var(--a)`, font-size's
///   own cycle. And with font-size's cycle through `lh` (`--a: 1lh; font-size:
///   var(--a)`), `--y: 1ex; line-height: var(--y)` beside `--num:
///   calc(var(--y) / 1px * 80)`: `--y` the parent's 10.75, the line-height
///   10.76px, the weight 860.75, `--x` (107.59375, 131.796875). Without the
///   weight, `--y: 1lh; line-height: var(--y)` is a cycle in Chrome as in the
///   fork: `--y` 0px.
#[test]
fn only_what_a_font_property_reaches_reads_the_parents_font() {
    let lh_20 = format!("{AXIS_20}; line-height: 20px");
    let weight = "--num: calc(var(--y) / 1px * 80); font-weight: var(--num); height: var(--y)";
    let cases: [(&str, &str, String, Widths, f64); 6] = [
        (
            "unused fallback",
            AXIS_20,
            "--num2: 900; font-weight: var(--num2, calc(var(--y) / 1px * 80)); --y: 1ex; \
             font-size: 40px; height: var(--y)"
                .to_owned(),
            (240.0, 320.0),
            24.0,
        ),
        (
            "font-size's cycle",
            AXIS_20,
            format!("--y: 1ex; font-size: calc(var(--y) * 3); {weight}"),
            (107.59375, 94.984375),
            0.0,
        ),
        (
            "line-height",
            &lh_20,
            "--y: 1lh; line-height: var(--y); --num: calc(var(--y) / 1px * 20); \
             font-weight: var(--num); height: var(--y)"
                .to_owned(),
            (107.59375, 94.984375),
            20.0,
        ),
        (
            "line-height, font-size in a cycle",
            &lh_20,
            "--a: 1em; font-size: var(--a); --y: 1lh; line-height: var(--y); \
             --num: calc(var(--y) / 1px * 20); font-weight: var(--num); height: var(--y)"
                .to_owned(),
            (107.59375, 94.984375),
            20.0,
        ),
        (
            "line-height, font-size in an lh cycle",
            &lh_20,
            "--a: 1lh; font-size: var(--a); --y: 1ex; line-height: var(--y); \
             --num: calc(var(--y) / 1px * 80); font-weight: var(--num); height: var(--y)"
                .to_owned(),
            (107.59375, 131.796875),
            10.75,
        ),
        (
            "line-height's cycle",
            &lh_20,
            "--y: 1lh; line-height: var(--y); height: var(--y)".to_owned(),
            (107.59375, 94.984375),
            0.0,
        ),
    ];
    for (case, parent, own, chrome, y) in cases {
        for order in [Declared::XFirst, Declared::XLast] {
            let [e, c] = measured(parent, &own, order, None);
            assert_chrome(&format!("{case}, {order:?}, own"), (e.0, c.0), chrome);
            let got = (e.2.expect("--y's height"), c.2.expect("--y's height"));
            assert_chrome(&format!("{case}, {order:?}, --y"), got, (y, y));
        }
    }
}

/// Only font-size's winning declaration, and the fallbacks it uses, are in its
/// cycle, and what it reaches does not move what a font property's chain reads
/// besides. Chrome 159, parent `{AXIS_20}`:
///
/// - `.lowfs`'s overridden `font-size: var(--y)` beside the block's own
///   `font-size: 40px; --y: 1ex; --num: calc(var(--y) / 1px * 80);
///   font-weight: var(--num)`: `--y` the parent's `1ex` (10.75), the weight
///   860.75, `--x` (240, 313.59375).
/// - The same chain beside `--a: 1em; font-size: var(--a)`, font-size's own
///   cycle (font-size inherited), with `.lowfs` or without: `--y` 10.75, the
///   weight 860.75, `--x` (107.59375, 131.796875).
/// - `font-size: var(--a, calc(var(--y) * 3))` with `--a: var(--c)` and
///   `--c: 40px` (a primary computed in the cascade, so the fallback's use is
///   known only then), `--y` in the weight's chain, alone or beside `--b: 1ex`
///   (`--num: calc((var(--y) * 0 + var(--b)) / 1px * 80)`, either order in the
///   `calc()`): `--y` and `--b` both 10.75, the rest as above.
/// - `font-family: InterT; --y: 1ex; font-size: calc(var(--y) * 3); --b: 1ex`
///   with the same `--num`, either order: `--y` is in font-size's cycle (its
///   initial 0px, font-size inherited), and `--b` still reads the parent's
///   AxisFace (10.75), not the element's InterT. `--x` (109.171875,
///   126.171875) in InterT, the weight 860.75; so without `--y` as well.
///
/// The case's custom property is read as the block's height. The fork used to
/// put what font-size's overridden or unused references reach, or what the
/// font-size node reached through the other declarations, in its cycle: `--x`
/// then read the inherited weight, and `--y` 0.
#[test]
fn font_sizes_unused_references_do_not_hold_the_chain() {
    let chain = "--y: 1ex; --num: calc(var(--y) / 1px * 80); font-weight: var(--num); \
                 height: var(--y); font-size: 40px";
    let fallback = "--c: 40px; --a: var(--c); font-size: var(--a, calc(var(--y) * 3)); \
                    --y: 1ex; font-weight: var(--num)";
    let family = "font-family: InterT; --y: 1ex; font-size: calc(var(--y) * 3); --b: 1ex; \
                  font-weight: var(--num); height: var(--b)";
    let y_first = "--num: calc((var(--y) * 0 + var(--b)) / 1px * 80)";
    let b_first = "--num: calc((var(--b) + var(--y) * 0) / 1px * 80)";
    let inter = (109.171875, 126.171875);
    let axis = (240.0, 313.59375);
    let axis_20 = (107.59375, 131.796875);
    let cyclic = "--a: 1em; font-size: var(--a); --y: 1ex; --num: calc(var(--y) / 1px * 80); \
                  font-weight: var(--num); height: var(--y)";
    let cases = [
        (
            "overridden font-size",
            chain.to_owned(),
            Some("lowfs"),
            axis,
        ),
        ("font-size in a cycle", cyclic.to_owned(), None, axis_20),
        (
            "font-size in a cycle, overridden",
            cyclic.to_owned(),
            Some("lowfs"),
            axis_20,
        ),
        (
            "font-size's fallback",
            format!("{fallback}; --num: calc(var(--y) / 1px * 80); height: var(--y)"),
            None,
            axis,
        ),
        (
            "font-size's fallback, --y first",
            format!("{fallback}; --b: 1ex; {y_first}; height: var(--b)"),
            None,
            axis,
        ),
        (
            "font-size's fallback, --b first",
            format!("{fallback}; --b: 1ex; {b_first}; height: var(--b)"),
            None,
            axis,
        ),
        (
            "font-size's cycle, --y first",
            format!("{family}; {y_first}"),
            None,
            inter,
        ),
        (
            "font-size's cycle, --b first",
            format!("{family}; {b_first}"),
            None,
            inter,
        ),
        (
            "another family",
            "font-family: InterT; --b: 1ex; --num: calc(var(--b) / 1px * 80); \
             font-weight: var(--num); height: var(--b)"
                .to_owned(),
            None,
            inter,
        ),
    ];
    for (case, own, class, chrome) in cases {
        for order in [Declared::XFirst, Declared::XLast] {
            let [e, c] = measured(AXIS_20, &own, order, class);
            assert_chrome(&format!("{case}, {order:?}, own"), (e.0, c.0), chrome);
            assert_chrome(&format!("{case}, {order:?}, child"), (e.1, c.1), chrome);
            let got = (e.2.expect("the height"), c.2.expect("the height"));
            assert_chrome(&format!("{case}, {order:?}, height"), got, (10.75, 10.75));
        }
    }
}
