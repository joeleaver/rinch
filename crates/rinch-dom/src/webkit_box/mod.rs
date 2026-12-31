//! `display: -webkit-box` / `-webkit-inline-box`, `-webkit-box-orient` and
//! `-webkit-line-clamp` (#1703).
//!
//! Stylo's servo build parses none of them: the two display values are
//! `#[cfg(feature = "gecko")]`, and the two properties are Gecko-only
//! longhands, so the declarations are dropped at parse and never reach the
//! cascade. rinch carries them through it as declarations Stylo keeps:
//! [`rewrite()`] runs on every author sheet and every inline `style` (and
//! presentational hint) before Stylo parses it, and turns
//!
//! - `-webkit-line-clamp: N` into `--rinch-webkit-line-clamp: N`,
//! - `-webkit-box-orient: vertical` into `--rinch-webkit-box-orient: vertical`,
//! - `-webkit-box-flex: N` into `--rinch-webkit-box-flex: N` (#2581), and
//!   `-webkit-box-pack`, `-webkit-box-align` and `-webkit-box-direction`
//!   into `--rinch-webkit-box-pack` and so on,
//! - `display: -webkit-box` into `display: flow-root; --rinch-webkit-display:
//!   -webkit-box` (`inline-block` for `-webkit-inline-box`): Chrome computes
//!   a box that clamps `flow-root`, and blockifies no child of one that does
//!   not (a `<span>` in a vertical `-webkit-box` stays inline, Chrome 155),
//!   so Stylo is given a display that blockifies nothing,
//!
//! each with the declaration's own `!important`. The rewritten declarations
//! sit in the rule they were written in, so specificity, origin, order and
//! importance are the cascade's own. Custom properties inherit, and these
//! must not, so [`apply`] does not read their computed values: it walks
//! the element's own matched declarations in cascade order ([`own_winner`]),
//! the way Stylo's cascade iterates them, and takes the first. The display
//! marker only counts where it beats every `display` declaration.
//!
//! What Chrome 155 does, and so what [`apply`] makes of them:
//! - `-webkit-box` with `-webkit-box-orient: vertical` and a
//!   `-webkit-line-clamp` of N computes `display: flow-root`, and its lines
//!   stop at the Nth: the box is as tall as N lines, the Nth ends in "…",
//!   and the lines after it are still laid out and painted below (an
//!   `overflow: hidden` clips them). The lines are counted through the
//!   box's block children (#2581, `RinchDocument::resolve_block_line_clamps`);
//! - otherwise Chrome lays `-webkit-box` out as a flex container (a column
//!   under `vertical`) whose run of inline content is one anonymous item, so
//!   `text-overflow` draws no "…" (`ComputedStyle::webkit_box`). rinch keeps
//!   the block Stylo was given as its computed `display`, so that a run is
//!   one anonymous block box, and makes its Taffy style the flex container
//!   (`ComputedStyle::legacy_box_taffy_style`, #2581); its items grow and
//!   shrink by `-webkit-box-flex` alone (`--rinch-webkit-box-flex`), and it
//!   places them by `-webkit-box-pack`, `-webkit-box-align` and
//!   `-webkit-box-direction`, Chrome ignoring `justify-content`,
//!   `align-items`, `align-self` and `flex-direction` there;
//! - `-webkit-line-clamp` or `-webkit-box-orient` on a box that is not
//!   `-webkit-box` does nothing.
//!
//! `word-break: break-word` (#2628), the legacy spelling of `overflow-wrap:
//! anywhere` with `word-break: normal`, is Gecko-only too. Every `word-break`
//! declaration is mirrored into `--rinch-word-break` ([`WORD_BREAK`]) and
//! `break-word` itself handed to Stylo as `normal`; `ComputedStyle::from_stylo`
//! reads the custom property and makes the element's `overflow-wrap`
//! `anywhere` where it says `break-word`.
//!
//! So are `text-indent`'s `hanging` and `each-line` (#2628): Stylo's servo
//! build parses the length alone and drops a declaration with either. Every
//! `text-indent` is handed to Stylo as its length and mirrored into
//! `--rinch-text-indent` ([`TEXT_INDENT`]) as its keywords (`none` for
//! neither).
//!
//! `hyphens` (#2621) goes the same way: Gecko-only in Stylo's servo build,
//! it is rewritten into `--rinch-hyphens`, a custom property, which inherits
//! as `hyphens` does, so its computed value is read directly
//! ([`HYPHENS`], `ComputedStyle::hyphens_none`). `-webkit-hyphens` is not:
//! Chrome 157 ignores `-webkit-hyphens: none` (a soft hyphen still breaks).
//!
//! A `var()` in any of them is carried into the custom property as written
//! (#2820), and substituted there by the cascade: [`apply`] reads such a
//! declaration's substituted value ([`substituted`]), and a
//! `-webkit-text-stroke` shorthand holding one is split where it is read
//! ([`stroke_half`]). A `display` or `text-indent` holding a `var()` is
//! handed to Stylo as written and mirrored into its custom property
//! (#2870): [`apply`] makes a substituted `-webkit-box` the legacy box (Stylo
//! made the declaration `inline`), and `ComputedStyle::from_stylo` splits a
//! substituted `text-indent` ([`VAR_MARKER`]). A `var()` that leaves
//! `hyphens`, `word-break` or `text-indent` invalid inherits
//! (`ComputedStyle::inherit_invalid_text`).
//! Known small divergences: `getComputedStyle`-style readers see `flow-root`/
//! `inline-block`, not `-webkit-box`; in nested CSS, declarations before a
//! nested rule in the same block are not rewritten; a comment after the
//! value makes the declaration unrecognised (Stylo then drops it, as
//! before).
//!
//! The module is split by responsibility: [`rewrite()`] turns the CSS text
//! into declarations Stylo keeps (and `field-sizing`, through
//! [`crate::field_sizing`]), `values` parses the values the readers take
//! back, [`apply`] (here) reads the element's own declarations, through
//! [`crate::own_declaration`], and `line_clamp` resolves a clamp whose lines
//! are in block children.

mod line_clamp;
mod rewrite;
#[cfg(test)]
mod tests;
mod values;

pub(crate) use rewrite::{light_dark_branch, rewrite};
pub(crate) use values::{
    VAR_MARKER, is_wide_keyword, parse_length_percentage, parse_stroke_width, split_text_indent,
    stroke_half,
};

use crate::computed_style::{ComputedStyle, DisplayValue};
use crate::own_declaration::{Declared, custom, has_var, own_winner, substituted};
use values::{parse_align, parse_background_clip_text, parse_direction, parse_flex, parse_pack};

const DISPLAY: &str = "rinch-webkit-display";
const CLAMP: &str = "rinch-webkit-line-clamp";
const ORIENT: &str = "rinch-webkit-box-orient";
const FLEX: &str = "rinch-webkit-box-flex";
const PACK: &str = "rinch-webkit-box-pack";
const ALIGN: &str = "rinch-webkit-box-align";
const DIRECTION: &str = "rinch-webkit-box-direction";
/// The custom property `hyphens` is carried in (#2621), without its `--`.
pub(crate) const HYPHENS: &str = "rinch-hyphens";
/// `accent-color` (#3774), Gecko-only in Stylo: inherited, as a custom
/// property is.
pub(crate) const ACCENT_COLOR: &str = "rinch-accent-color";
/// The custom property every `word-break` declaration is mirrored into
/// (#2628), without its `--`: `break-word` is Gecko-only in Stylo's servo
/// build, so it reaches the cascade only here (see [`rewrite_list`](rewrite::rewrite_list)).
pub(crate) const WORD_BREAK: &str = "rinch-word-break";
/// The custom property the keywords of every `text-indent` declaration are
/// mirrored into (#2628), without its `--`: Stylo's servo build parses a
/// length or percentage alone, and drops `37px hanging` whole.
pub(crate) const TEXT_INDENT: &str = "rinch-text-indent";
/// The custom properties `-webkit-text-fill-color`, `-webkit-text-stroke-width`,
/// `-webkit-text-stroke-color` (the `-webkit-text-stroke` shorthand sets the
/// last two) and `paint-order` are carried in (#2719), without their `--`:
/// all four are Gecko-only in Stylo's servo build. They inherit, as custom
/// properties do, so their computed values are read directly
/// (`ComputedStyle::text_paint`).
pub(crate) const TEXT_FILL_COLOR: &str = "rinch-text-fill-color";
pub(crate) const TEXT_STROKE_WIDTH: &str = "rinch-text-stroke-width";
pub(crate) const TEXT_STROKE_COLOR: &str = "rinch-text-stroke-color";
pub(crate) const PAINT_ORDER: &str = "rinch-paint-order";
/// The custom property a `background-clip` (or `-webkit-background-clip`)
/// list holding `text` is carried in (#2719), without its `--`: Stylo's servo
/// build drops the whole declaration. Not inherited, so it is read from the
/// element's own declarations ([`apply`]), where any `background-clip`
/// longhand Stylo did keep (one without `text`, or the one the `background`
/// shorthand sets) beats it in cascade order.
pub(crate) const BACKGROUND_CLIP: &str = "rinch-background-clip";

/// Whether any style sheet or inline style has been rewritten to carry one of
/// the text-paint properties (#2719). Until one has, nothing reads them back:
/// a page that never writes them pays no custom-property look-up for them.
static TEXT_PAINT_SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether a declaration carrying a text-paint property has ever been
/// rewritten ([`TEXT_PAINT_SEEN`]).
pub(crate) fn text_paint_seen() -> bool {
    TEXT_PAINT_SEEN.load(std::sync::atomic::Ordering::Relaxed)
}

fn note_text_paint() {
    TEXT_PAINT_SEEN.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Whether any style sheet or inline style has carried a `var()` into
/// `hyphens`, `word-break` or `text-indent` (#2870). Until one has, no
/// element's value of them can be invalid at computed-value time, and
/// nothing looks for one (`ComputedStyle::inherit_invalid_text`).
static VAR_REWRITE_SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether a `var()` has ever been carried into `hyphens`, `word-break` or
/// `text-indent` ([`VAR_REWRITE_SEEN`]).
pub(crate) fn var_rewrite_seen() -> bool {
    VAR_REWRITE_SEEN.load(std::sync::atomic::Ordering::Relaxed)
}

fn note_var_rewrite() {
    VAR_REWRITE_SEEN.store(true, std::sync::atomic::Ordering::Relaxed);
}

thread_local! {
    static NAMES: [style::Atom; 8] =
        [DISPLAY, CLAMP, ORIENT, FLEX, PACK, ALIGN, DIRECTION, BACKGROUND_CLIP]
            .map(style::Atom::from);
}

/// Whether the element or an ancestor declares any of them: custom
/// properties inherit, so one declared on the element is in its computed
/// map. Most elements have none, and [`apply`] is skipped for them.
pub(crate) fn may_declare(cv: &style::properties::ComputedValues) -> bool {
    let props = cv.custom_properties();
    if props.inherited.is_empty() && props.non_inherited.is_empty() {
        return false;
    }
    // `--rinch-background-clip` (the last name) is looked for only once a
    // sheet has carried it (#2719): a page that never writes it pays nothing.
    let names = if text_paint_seen() { 8 } else { 7 };
    NAMES.with(|all| {
        all[..names].iter().any(|name| {
            props
                .get(
                    style::properties_and_values::rule::Descriptors::unregistered(),
                    name,
                )
                .is_some()
        })
    })
}

/// Resolve the three properties on `style`, just converted from `cv`;
/// `parent` is the parent element's style (for `inherit`).
pub(crate) fn apply(
    cv: &style::properties::ComputedValues,
    guard: &style::shared_lock::SharedRwLockReadGuard,
    parent: Option<&ComputedStyle>,
    style: &mut ComputedStyle,
) {
    use style::properties::CSSWideKeyword;
    let inherit = |k: &CSSWideKeyword| matches!(k, CSSWideKeyword::Inherit);
    // `background-clip: text` (#2719): the marker where it beats every
    // `background-clip` longhand Stylo kept, the `background` shorthand's
    // included.
    style.background_clip_text = own_winner(cv, guard, |d| {
        if matches!(
            d.id(),
            style::properties::PropertyDeclarationId::Longhand(
                style::properties::LonghandId::BackgroundClip
            )
        ) {
            return Some(Vec::new());
        }
        custom(d, BACKGROUND_CLIP).map(|d| match substituted(cv, BACKGROUND_CLIP, d) {
            Declared::Value(v) => parse_background_clip_text(&v).unwrap_or_default(),
            Declared::Keyword(k) if inherit(&k) => parent
                .map(|p| p.background_clip_text.clone())
                .unwrap_or_default(),
            Declared::Keyword(_) => Vec::new(),
        })
    })
    .unwrap_or_default();
    let clamp =
        own_winner(cv, guard, |d| custom(d, CLAMP)).and_then(|d| match substituted(cv, CLAMP, d) {
            Declared::Value(v) => v.strip_prefix('+').unwrap_or(&v).parse::<u32>().ok(),
            Declared::Keyword(k) if inherit(&k) => parent.and_then(|p| p.webkit_line_clamp),
            Declared::Keyword(_) => None,
        });
    let vertical =
        own_winner(cv, guard, |d| custom(d, ORIENT)).is_some_and(|d| {
            match substituted(cv, ORIENT, d) {
                Declared::Value(v) => {
                    v.eq_ignore_ascii_case("vertical") || v.eq_ignore_ascii_case("block-axis")
                }
                Declared::Keyword(k) => {
                    inherit(&k) && parent.is_some_and(|p| p.webkit_box_vertical)
                }
            }
        });
    style.webkit_line_clamp = clamp;
    style.webkit_box_vertical = vertical;
    style.line_clamp = None;
    style.webkit_box_flex = own_winner(cv, guard, |d| custom(d, FLEX))
        .and_then(|d| match substituted(cv, FLEX, d) {
            Declared::Value(v) => parse_flex(&v),
            Declared::Keyword(k) if inherit(&k) => parent.map(|p| p.webkit_box_flex),
            Declared::Keyword(_) => None,
        })
        .unwrap_or(0.0);
    // `-webkit-box-pack`, `-webkit-box-align`, `-webkit-box-direction`
    // (#2581): read where the box is a legacy flex one.
    style.webkit_box_pack = own_winner(cv, guard, |d| custom(d, PACK))
        .and_then(|d| match substituted(cv, PACK, d) {
            Declared::Value(v) => parse_pack(&v),
            Declared::Keyword(k) if inherit(&k) => parent.map(|p| p.webkit_box_pack),
            Declared::Keyword(_) => None,
        })
        .unwrap_or_default();
    style.webkit_box_align = own_winner(cv, guard, |d| custom(d, ALIGN))
        .and_then(|d| match substituted(cv, ALIGN, d) {
            Declared::Value(v) => parse_align(&v),
            Declared::Keyword(k) if inherit(&k) => parent.map(|p| p.webkit_box_align),
            Declared::Keyword(_) => None,
        })
        .unwrap_or_default();
    style.webkit_box_reverse = own_winner(cv, guard, |d| custom(d, DIRECTION))
        .and_then(|d| match substituted(cv, DIRECTION, d) {
            Declared::Value(v) => parse_direction(&v),
            Declared::Keyword(k) if inherit(&k) => parent.map(|p| p.webkit_box_reverse),
            Declared::Keyword(_) => None,
        })
        .unwrap_or(false);
    // An item of a legacy box laid out as a flex container (#2581).
    style.webkit_box_item = parent
        .filter(|p| p.webkit_box && p.line_clamp.is_none())
        .map(|p| p.webkit_box_vertical);
    // The marker counts only where it beats every `display` declaration.
    let marker = own_winner(cv, guard, |d| {
        if matches!(
            d.id(),
            style::properties::PropertyDeclarationId::Longhand(
                style::properties::LonghandId::Display
            )
        ) {
            return Some(None);
        }
        // A `var()` (#2870) counts where it substitutes a legacy box.
        custom(d, DISPLAY).map(|d| {
            let via_var = matches!(&d, Declared::Value(v) if has_var(v));
            match substituted(cv, DISPLAY, d) {
                Declared::Value(v) if v.eq_ignore_ascii_case("-webkit-inline-box") => {
                    Some((true, via_var))
                }
                Declared::Value(v) if v.eq_ignore_ascii_case("-webkit-box") => {
                    Some((false, via_var))
                }
                _ => None,
            }
        })
    })
    .flatten();
    let Some((inline, via_var)) = marker else {
        return;
    };
    // Stylo cannot parse a substituted `-webkit-box`, and made the
    // declaration invalid at computed-value time: `inline`, or the `block`
    // it blockifies to. The box is what the rewrite gives a written-out one,
    // `flow-root` or `inline-block` (or `flow-root` blockified).
    if via_var {
        match style.display {
            DisplayValue::Inline => {
                style.display = if inline {
                    DisplayValue::InlineBlock
                } else {
                    DisplayValue::Block
                };
                style.flow_root = !inline;
                style.inline_level_before_blockify = inline;
            }
            DisplayValue::Block => style.flow_root = true,
            _ => {}
        }
    }
    // `display: none` and the like were decided by Stylo; only a box Stylo
    // made of the rewrite is changed.
    if !matches!(
        style.display,
        DisplayValue::Flex
            | DisplayValue::InlineFlex
            | DisplayValue::Block
            | DisplayValue::InlineBlock
    ) {
        return;
    }
    style.webkit_box = true;
    // Chrome lays a legacy box that does not clamp out with the flex
    // algorithm, a run of inline content as one anonymous item. Its computed
    // `display` stays the block Stylo was given: as a flex container here
    // each inline child was an item of its own (`Hello <b>world</b> and more`
    // in a vertical one: 72 tall, Chrome 24), where a block container makes
    // a run one anonymous block box. Its Taffy style is the flex container
    // (`ComputedStyle::legacy_box_taffy_style`, #2581), and its text draws no
    // `text-overflow` "…", as an anonymous flex item's does not
    // (`ComputedStyle::webkit_box`).
    if let Some(n) = clamp.filter(|_| vertical) {
        style.display = if inline {
            DisplayValue::InlineBlock
        } else {
            DisplayValue::Block
        };
        style.line_clamp = Some(n);
    }
}
