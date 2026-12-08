//! Vertical-align shifts of inline spans and atomic inlines.

use super::*;

impl RinchDocument {
    /// The `vertical-align` shift (#724) a `vertical_align` value gives a text
    /// run, as an unscaled layout-pixel offset in rinch's Y-down convention:
    /// **positive moves the glyph down**, negative up.
    ///
    /// Three cases:
    ///
    /// - `Baseline` and the five keywords with no consumer yet
    ///   (`Top`/`TextTop`/`Middle`/`Bottom`/`TextBottom` — see
    ///   [`crate::computed_style::VerticalAlignValue`]'s doc) answer `0.0`.
    /// - `Sub`/`Super` answer a fixed fraction of `parent_font_size` — CSS 2.1
    ///   §10.8.1 says `sub`/`super` lower/raise the box "to the proper
    ///   position for subscripts/superscripts **of the parent's box**",
    ///   UA-defined, so there is no spec algorithm to match: Chrome instead
    ///   reads the OS/2 table's actual sub/superscript metrics of the
    ///   parent's font at its size, non-linearly (measured: at 24px Inter the
    ///   ratio to font-size is ~8% off the 16px ratio, almost certainly
    ///   device-pixel rounding inside Chrome's own layout, not a simpler
    ///   closed form). `SUB_RATIO`/`SUPER_RATIO` below are that *ratio*,
    ///   calibrated once against the one case this issue asks for — Chrome
    ///   153, the bundled Inter, a 16px parent (`crates/rinch-dom/tests/it/inline_formatting/vertical_align_tests.rs`
    ///   has the measurement) — and applied linearly to any `parent_font_size`.
    ///   Exact only at that calibration point; elsewhere it is a documented
    ///   approximation, like the five keywords above.
    /// - A `<length>`/`<percentage>` resolves through
    ///   [`crate::computed_style::values::LengthPercentageValue::resolve`]
    ///   against **this element's own** `line-height` (its own box, not the
    ///   parent's — the one place `sub`/`super` and a length disagree about
    ///   whose metrics apply, both measured against Chrome 153 with Inter).
    ///   CSS's sign (positive raises) is the opposite of this function's, so
    ///   the resolved value is negated on the way out.
    pub(crate) fn vertical_align_shift_px(
        computed: &crate::computed_style::ComputedStyle,
        parent_font_size: f32,
    ) -> f32 {
        use crate::computed_style::VerticalAlignValue;
        // Calibration: Chrome 153, bundled Inter, 16px parent `font-size`
        // (line-height does not move it — verified at 16px/32px line-height,
        // same 16px font-size, identical shift both times).
        const SUB_RATIO: f32 = 67.0 / 256.0; // 4.1875px at a 16px parent
        const SUPER_RATIO: f32 = 405.0 / 1024.0; // 6.328125px at a 16px parent
        match computed.vertical_align {
            VerticalAlignValue::Sub => SUB_RATIO * parent_font_size,
            VerticalAlignValue::Super => -(SUPER_RATIO * parent_font_size),
            VerticalAlignValue::LengthPercentage(lp) => -lp.resolve(computed.line_height_px()),
            VerticalAlignValue::Baseline
            | VerticalAlignValue::Top
            | VerticalAlignValue::TextTop
            | VerticalAlignValue::Middle
            | VerticalAlignValue::Bottom
            | VerticalAlignValue::TextBottom => 0.0,
        }
    }

    /// Where parley puts `id`'s baseline (#1357): its offset from its line's
    /// baseline, in rinch's Y-down sign, which is every inline element's own
    /// [`Self::vertical_align_shift_px`] from `id` up to the IFC root, added
    /// outermost first and rounded once, as parley adds and rounds a span's
    /// baseline offset in a quantized layout (`style_metrics.rs`). A `display:
    /// contents` element has no box and moves nothing; the walk stops at the
    /// first element that is neither (the IFC root, an anonymous box's
    /// container). The keywords parley would align by their font metrics are
    /// `0.0` here, as they are in the parley style ([`Self::span_vertical_align`]).
    pub(crate) fn composed_vertical_align_shift<'a>(
        get: impl Fn(RawNodeId) -> Option<&'a Node>,
        id: RawNodeId,
    ) -> f32 {
        Self::composed_vertical_align_exact(get, id).round()
    }

    /// Whether `id` or an inline element around it (up to the IFC root, as
    /// [`Self::composed_vertical_align_shift`] walks) declares one of the
    /// keywords parley places by font metrics or by the line
    /// (`top`/`middle`/`bottom`/`text-top`/`text-bottom`, #1357): where its
    /// baseline went is then read from the layout, not added up here.
    pub(super) fn vertical_align_from_metrics<'a>(
        get: impl Fn(RawNodeId) -> Option<&'a Node>,
        id: RawNodeId,
    ) -> bool {
        let mut cur = get(id);
        for _ in 0..64 {
            let Some(el) = cur.filter(|n| n.is_element()) else {
                break;
            };
            let contents = el.inline_flow_role() == crate::node::InlineFlowRole::Contents;
            if !contents && el.display_mode != crate::node::DisplayMode::Inline {
                break;
            }
            if !contents && is_metrics_vertical_align(el.computed_style.vertical_align) {
                return true;
            }
            cur = el.parent.and_then(&get);
        }
        false
    }

    /// [`Self::composed_vertical_align_shift`] before it is rounded: what a
    /// span standing for `id`'s shift passes parley, which rounds it.
    pub(super) fn composed_vertical_align_exact<'a>(
        get: impl Fn(RawNodeId) -> Option<&'a Node>,
        id: RawNodeId,
    ) -> f32 {
        // Collected innermost first, added outermost first.
        let mut own: [f32; 64] = [0.0; 64];
        let mut n = 0;
        let mut cur = get(id);
        // Inline nesting is shallow; the bound only guards a cycle.
        for _ in 0..64 {
            let Some(el) = cur.filter(|n| n.is_element()) else {
                break;
            };
            let parent = el.parent.and_then(&get);
            if el.inline_flow_role() == crate::node::InlineFlowRole::Contents {
                cur = parent;
                continue;
            }
            if el.display_mode != crate::node::DisplayMode::Inline {
                break;
            }
            if el.computed_style.vertical_align != VerticalAlignValue::Baseline {
                let parent_font_size =
                    parent.map_or(el.computed_style.font_size, |p| p.computed_style.font_size);
                own[n] = Self::vertical_align_shift_px(&el.computed_style, parent_font_size);
                n += 1;
            }
            cur = parent;
        }
        own[..n].iter().rev().fold(0.0f32, |acc, s| acc + s)
    }

    /// The parley `VerticalAlign` of an inline element's span (#1357): its
    /// shift from its parent span, [`Self::vertical_align_shift_px`], as a
    /// length raising it, so that parley places the span box by it and grows
    /// the line to hold it (CSS 2.1 §10.8). `sub` and `super` stay rinch's
    /// Chrome-calibrated amounts rather than parley's `font-size / 5` and `/ 3`.
    /// The keywords placed against font metrics or the line
    /// (`top`/`middle`/`bottom`/`text-top`/`text-bottom`) are parley's own
    /// (#1357), as an atomic inline's are ([`atomic_vertical_align`]).
    /// Parley's span style inherits, so a span that does not move pushes
    /// `BASELINE` too.
    /// Unscaled: parley scales a style's length itself.
    pub(crate) fn span_vertical_align(
        computed: &crate::computed_style::ComputedStyle,
        parent_font_size: f32,
    ) -> parley::style::VerticalAlign {
        use parley::style::VerticalAlign as V;
        match computed.vertical_align {
            VerticalAlignValue::Top => return V::TOP,
            VerticalAlignValue::Bottom => return V::BOTTOM,
            VerticalAlignValue::Middle => return V::MIDDLE,
            VerticalAlignValue::TextTop => return V::TEXT_TOP,
            VerticalAlignValue::TextBottom => return V::TEXT_BOTTOM,
            _ => {}
        }
        let shift = Self::vertical_align_shift_px(computed, parent_font_size);
        if shift == 0.0 {
            parley::style::VerticalAlign::BASELINE
        } else {
            parley::style::VerticalAlign::length(-shift)
        }
    }
}
