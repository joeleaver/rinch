//! Extract keyframe stop values from Stylo's KeyframesAnimation.

use crate::computed_style::ComputedStyle;
use crate::transition::types::{AnimatableTransform, AnimatableValue, TransitionProperty};
use style::shared_lock::SharedRwLockReadGuard;
use style::stylesheets::keyframes_rule::{KeyframesAnimation, KeyframesStepValue};

use std::cell::Cell;

use super::stop_values::convert_declaration;
use super::types::{KeyframeStop, StopDeps};
use crate::transition::types::{TimingFunction, convert_timing_function};

/// Extract KeyframeStops from a Stylo KeyframesAnimation.
///
/// For `Declarations` steps the stop's *typed* specified value is matched
/// directly — the same discipline `plain_inset` uses on the inset fast path —
/// rather than serialised to CSS text and re-parsed. A `ComputedValues` step
/// (the 0%/100% Stylo generates for a missing `from`/`to`) and any property an
/// authored 0%/100% stop leaves out take the element's base value, for the
/// properties the rule animates and no others (`refresh_implicit_values`,
/// #781).
///
/// `parent_color` is what a `color: currentcolor` stop inherits,
/// `parent_font_size` what a `font-size` `em` or percentage stop resolves
/// against, and `root_font_size` what a `rem` stop resolves against.
pub fn extract_keyframe_stops(
    animation: &KeyframesAnimation,
    base_style: &ComputedStyle,
    parent_color: Option<peniko::Color>,
    parent_font_size: f32,
    root_font_size: f32,
    guard: &SharedRwLockReadGuard,
) -> Vec<KeyframeStop> {
    let basis = StopBasis::new(base_style, parent_color, parent_font_size, root_font_size);
    extract_keyframe_stops_against(animation, base_style, &basis, guard)
}

/// [`extract_keyframe_stops`] against a [`StopBasis`], which records which of
/// its inputs the authored stops read ([`StopBasis::read`]).
pub(crate) fn extract_keyframe_stops_against(
    animation: &KeyframesAnimation,
    base_style: &ComputedStyle,
    basis: &StopBasis,
    guard: &SharedRwLockReadGuard,
) -> Vec<KeyframeStop> {
    let mut stops = Vec::new();

    for step in &animation.steps {
        let percentage = step.start_offset.percentage.0;

        let (values, timing_function) = match &step.value {
            // Auto-generated step: filled with base values below.
            KeyframesStepValue::ComputedValues => (Vec::new(), None),
            KeyframesStepValue::Declarations { block } => {
                let block = block.read_with(guard);
                let values = extract_declaration_values(block, basis);

                // Extract per-keyframe timing function if declared
                let tf = if step.declared_timing_function {
                    step.get_animation_timing_function(guard)
                        .and_then(|spec_tf| convert_specified_timing_function(&spec_tf))
                } else {
                    None
                };

                (values, tf)
            }
        };

        stops.push(KeyframeStop {
            percentage,
            values,
            timing_function,
            implicit: Vec::new(),
        });
    }

    // Which properties each 0%/100% stop takes from the base style depends on
    // the authored stops alone, so it is settled here, once.
    let mut animated: Vec<TransitionProperty> = Vec::new();
    for stop in &stops {
        for (p, _) in &stop.values {
            if !animated.contains(p) {
                animated.push(*p);
            }
        }
    }
    for stop in &mut stops {
        if stop.percentage == 0.0 || stop.percentage == 1.0 {
            stop.implicit = animated
                .iter()
                .copied()
                .filter(|p| !stop.values.iter().any(|(q, _)| q == p))
                .collect();
        }
    }

    refresh_implicit_values(&mut stops, base_style);
    stops
}

/// What an authored keyframe stop resolves against — the element's
/// `font-size` (`em`), its parent's (a `font-size` `em` or percentage), the
/// root element's (`rem`), the element's `color` and its parent's
/// (`currentcolor`) — and which of them the stops actually read.
///
/// The reads are recorded so a cascade of a running animation re-extracts its
/// stops only when an input they read moved (#766): a `to { transform: … }`
/// spin reads none of them, so a hover that changes the element's `color`
/// costs it nothing. The same record decides when a sample has to resolve the
/// stops again (#2056, [`super::rebase_node_stops`]): CSS computes a keyframe
/// at each sample, so `font-size` and `color` here are the values the element
/// has **at that sample**, its animated ones included.
#[derive(Clone)]
pub(crate) struct StopBasis {
    font_size: f32,
    parent_font_size: f32,
    root_font_size: f32,
    color: Option<peniko::Color>,
    parent_color: Option<peniko::Color>,
    read: Cell<StopDeps>,
}

impl StopBasis {
    pub(crate) fn new(
        base_style: &ComputedStyle,
        parent_color: Option<peniko::Color>,
        parent_font_size: f32,
        root_font_size: f32,
    ) -> Self {
        Self::from_parts(
            base_style.font_size,
            base_style.color,
            parent_color,
            parent_font_size,
            root_font_size,
        )
    }

    pub(crate) fn from_parts(
        font_size: f32,
        color: Option<peniko::Color>,
        parent_color: Option<peniko::Color>,
        parent_font_size: f32,
        root_font_size: f32,
    ) -> Self {
        Self {
            font_size,
            parent_font_size,
            root_font_size,
            color,
            parent_color,
            read: Cell::new(StopDeps::default()),
        }
    }

    /// This basis with the element's own `font-size` and `color` replaced by
    /// the ones it has at a sample, and nothing read yet.
    pub(crate) fn at(&self, font_size: f32, color: Option<peniko::Color>) -> Self {
        Self {
            font_size,
            color,
            read: Cell::new(StopDeps::default()),
            ..self.clone()
        }
    }

    /// The element's own `font-size` and `color` in this basis.
    pub(crate) fn own(&self) -> (f32, Option<peniko::Color>) {
        (self.font_size, self.color)
    }

    /// The inputs read so far.
    pub(crate) fn read(&self) -> StopDeps {
        self.read.get()
    }

    /// Whether every input `deps` names has the same value here as in
    /// `other`.
    pub(crate) fn agrees_on(&self, other: &StopBasis, deps: StopDeps) -> bool {
        (!deps.em || self.font_size == other.font_size)
            && (!deps.parent_em || self.parent_font_size == other.parent_font_size)
            && (!deps.rem || self.root_font_size == other.root_font_size)
            && (!deps.color || self.color == other.color)
            && (!deps.parent_color || self.parent_color == other.parent_color)
    }

    fn note(&self, f: impl FnOnce(&mut StopDeps)) {
        let mut d = self.read.get();
        f(&mut d);
        self.read.set(d);
    }

    pub(super) fn em(&self) -> f32 {
        self.note(|d| d.em = true);
        self.font_size
    }

    pub(super) fn parent_em(&self) -> f32 {
        self.note(|d| d.parent_em = true);
        self.parent_font_size
    }

    pub(super) fn rem(&self) -> f32 {
        self.note(|d| d.rem = true);
        self.root_font_size
    }

    pub(super) fn color(&self) -> Option<peniko::Color> {
        self.note(|d| d.color = true);
        self.color
    }

    pub(super) fn parent_color(&self) -> Option<peniko::Color> {
        self.note(|d| d.parent_color = true);
        self.parent_color
    }
}

/// Re-read every 0% and 100% stop's implicit values — the properties the rule
/// animates and that stop does not author ([`KeyframeStop::implicit`], set at
/// extraction) — from the element's **current** base style: Web Animations'
/// neutral keyframe (#781).
///
/// "Animates" is the set of properties the authored stops set, so a `to`-only
/// `transform` spin carries `transform` in its implicit `from` and nothing
/// else: it does not pin the element's `color` or `opacity` at the values they
/// had when it started. Run at extraction and again on every cascade of a node
/// whose animation keeps its stops, so the implicit values follow the base
/// style (a `to { background-color: … }` fade starts from the background the
/// element has now). Only the implicit properties are read from the base
/// style, and a rule with none costs a scan of its stops.
pub(crate) fn refresh_implicit_values(stops: &mut [KeyframeStop], base_style: &ComputedStyle) {
    for stop in stops.iter_mut() {
        if stop.implicit.is_empty() {
            continue;
        }
        let KeyframeStop {
            values, implicit, ..
        } = stop;
        // Drop the old base values, so what is left is what the rule authors.
        values.retain(|(p, _)| !implicit.contains(p));
        values.extend(
            implicit
                .iter()
                .filter_map(|&p| Some((p, base_style_value(base_style, p)?))),
        );
    }
}

/// Resolve every stop's **authored** values again against `basis`, keeping its
/// implicit (base) ones (#2056): the per-sample half of keyframe extraction.
/// `stops` are the ones [`extract_keyframe_stops_against`] produced from
/// `animation`, one per step, so the two zip.
pub(crate) fn rebase_authored_values(
    stops: &mut [KeyframeStop],
    animation: &KeyframesAnimation,
    basis: &StopBasis,
    guard: &SharedRwLockReadGuard,
) {
    for (stop, step) in stops.iter_mut().zip(&animation.steps) {
        let KeyframesStepValue::Declarations { block } = &step.value else {
            continue;
        };
        let mut values = extract_declaration_values(block.read_with(guard), basis);
        values.extend(
            stop.values
                .drain(..)
                .filter(|(p, _)| stop.implicit.contains(p)),
        );
        stop.values = values;
    }
}

/// The element's base value for one animatable property, for an implicit
/// keyframe stop. `None` for a property the base style does not carry here
/// (a background that is not a plain colour, an unset `color` or border
/// colour), which the stop then leaves out.
fn base_style_value(
    style: &ComputedStyle,
    property: TransitionProperty,
) -> Option<AnimatableValue> {
    use crate::computed_style::BackgroundValue;

    Some(match property {
        TransitionProperty::Opacity => AnimatableValue::Float(style.opacity),
        TransitionProperty::BackgroundColor => match &style.background {
            BackgroundValue::Color(c) => AnimatableValue::Color(*c),
            _ => return None,
        },
        TransitionProperty::Color => AnimatableValue::Color(style.color?),
        TransitionProperty::Visibility => AnimatableValue::Visibility(style.visibility),
        TransitionProperty::BorderTopColor => AnimatableValue::Color(style.border_top_color?),
        TransitionProperty::BorderRightColor => AnimatableValue::Color(style.border_right_color?),
        TransitionProperty::BorderBottomColor => AnimatableValue::Color(style.border_bottom_color?),
        TransitionProperty::BorderLeftColor => AnimatableValue::Color(style.border_left_color?),
        // The layout properties (#767). Without them a `to`-only `width` stop
        // had nothing to start from and snapped to its end value on the first
        // frame. An `auto` base is carried as `auto`: it does not interpolate
        // with a length, so the animation flips at the midpoint, as in Chrome.
        TransitionProperty::Width => AnimatableValue::Dimension(style.width),
        TransitionProperty::Height => AnimatableValue::Dimension(style.height),
        TransitionProperty::PaddingTop => AnimatableValue::LengthPercentage(style.padding_top),
        TransitionProperty::PaddingRight => AnimatableValue::LengthPercentage(style.padding_right),
        TransitionProperty::PaddingBottom => {
            AnimatableValue::LengthPercentage(style.padding_bottom)
        }
        TransitionProperty::PaddingLeft => AnimatableValue::LengthPercentage(style.padding_left),
        TransitionProperty::BorderTopWidth => {
            AnimatableValue::LengthPercentage(style.border_top_width)
        }
        TransitionProperty::BorderRightWidth => {
            AnimatableValue::LengthPercentage(style.border_right_width)
        }
        TransitionProperty::BorderBottomWidth => {
            AnimatableValue::LengthPercentage(style.border_bottom_width)
        }
        TransitionProperty::BorderLeftWidth => {
            AnimatableValue::LengthPercentage(style.border_left_width)
        }
        TransitionProperty::MarginTop => AnimatableValue::LengthPercentageAuto(style.margin_top),
        TransitionProperty::MarginRight => {
            AnimatableValue::LengthPercentageAuto(style.margin_right)
        }
        TransitionProperty::MarginBottom => {
            AnimatableValue::LengthPercentageAuto(style.margin_bottom)
        }
        TransitionProperty::MarginLeft => AnimatableValue::LengthPercentageAuto(style.margin_left),
        TransitionProperty::FontSize => AnimatableValue::Float(style.font_size),
        TransitionProperty::BackgroundPositionX => {
            AnimatableValue::LengthPercentage(style.background_position_x)
        }
        TransitionProperty::BackgroundPositionY => {
            AnimatableValue::LengthPercentage(style.background_position_y)
        }
        // The whole function list, percentage translates included — carrying
        // only the matrix dropped those for the whole animation (#403), and
        // carrying it as one `matrix()` would make it decompose against every
        // authored stop rather than pair with it (#414).
        TransitionProperty::Transform => {
            AnimatableValue::Transform(AnimatableTransform::from_style(&style.transform))
        }
        // `min-*`, `max-*`, the insets, the gaps and `flex-basis` (#3399),
        // each keyword (`auto`, `none`, `normal`) carried as a keyword.
        p if p.is_layout_sizing() => crate::transition::layout_props::read(style, p)?,
        // SVG's paint properties, on an SVG element only (#3308).
        p if p.is_svg() => {
            let svg = style.svg.as_deref()?;
            match p {
                TransitionProperty::Fill => AnimatableValue::SvgPaint(svg.fill),
                TransitionProperty::Stroke => AnimatableValue::SvgPaint(svg.stroke),
                TransitionProperty::FillOpacity => AnimatableValue::Float(svg.fill_opacity),
                TransitionProperty::StrokeOpacity => AnimatableValue::Float(svg.stroke_opacity),
                TransitionProperty::StrokeWidth => {
                    AnimatableValue::LengthPercentage(svg.stroke_width)
                }
                TransitionProperty::StrokeDasharray => {
                    AnimatableValue::DashArray(svg.stroke_dasharray.clone())
                }
                TransitionProperty::StrokeDashoffset => {
                    AnimatableValue::LengthPercentage(svg.stroke_dashoffset)
                }
                _ => return None,
            }
        }
        // SVG's geometry properties, on an SVG element only (#3308).
        p if p.is_svg_geometry() => {
            let g = style.svg_geometry.as_deref()?;
            match p {
                TransitionProperty::Cx => AnimatableValue::LengthPercentage(g.cx),
                TransitionProperty::Cy => AnimatableValue::LengthPercentage(g.cy),
                TransitionProperty::R => AnimatableValue::LengthPercentage(g.r),
                TransitionProperty::Rx => AnimatableValue::LengthPercentageAuto(g.rx),
                TransitionProperty::Ry => AnimatableValue::LengthPercentageAuto(g.ry),
                TransitionProperty::X => AnimatableValue::LengthPercentage(g.x),
                TransitionProperty::Y => AnimatableValue::LengthPercentage(g.y),
                TransitionProperty::D => AnimatableValue::Path(g.d.clone()),
                _ => return None,
            }
        }
        _ => return None,
    })
}

/// Extract animatable values from a PropertyDeclarationBlock.
fn extract_declaration_values(
    block: &style::properties::PropertyDeclarationBlock,
    basis: &StopBasis,
) -> Vec<(TransitionProperty, AnimatableValue)> {
    let mut values = Vec::new();

    for declaration in block.normal_declaration_iter() {
        if let Some((prop, val)) = convert_declaration(declaration, basis) {
            values.push((prop, val));
        }
    }

    values
}

/// Convert a specified timing function to our TimingFunction (a keyframe's
/// own `animation-timing-function`). Computing one needs no context, so it
/// goes through the same converter as the computed values (#1564).
fn convert_specified_timing_function(
    tf: &style::values::specified::easing::TimingFunction,
) -> Option<TimingFunction> {
    Some(convert_timing_function(
        &tf.to_computed_value_without_context(),
    ))
}
