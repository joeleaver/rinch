//! A running `color` / `font-size` transition or animation goes through the
//! cascade (#777, #787).
//!
//! The tick writes a sample into the node's own `ComputedStyle`, and for most
//! properties that is the whole of its reach. Two are different. `color` and
//! `font-size` **inherit**, and CSS inherits the *animated* value — so a
//! button's label span fades with the button, and a block's text grows with
//! it — and `font-size` is the basis of every `em` length on the node itself.
//! Stylo had already resolved all of those against the unanimated value, so
//! the label snapped to the end colour and a `width: 6em` stayed put.
//!
//! So such a node is cascaded with its samples **in** Stylo's cascade, at the
//! animation and transition levels where a browser puts them
//! ([`RinchDocument::cascade_samples`]), and that style is its primary — the
//! one its descendants inherit, and the one its `ComputedStyle` is built
//! from. The rules alone are cascaded too, into `Node::base_style`: that is
//! the cascaded value a transition diffs against and an animation's implicit
//! stop takes, so a sample is never read back as a change. The samples are
//! kept there too, so that one the same pass starts, ends or replaces is
//! noticed and the node cascaded again ([`RinchDocument::animated_cascade_stale`],
//! #3917).
//!
//! Each tick that moves such a sample puts the node on
//! `Animations::animated_recascade`, which the next `resolve_layout` cascades
//! again (whoever called the tick), and the child-cascade rule carries the
//! change to whatever inherits it. Neither the node nor those descendants
//! match selectors again (#2571): their rules are unchanged, so each keeps
//! the rule node of its last match (`resolve.rs`, `reuse`). SVG's inherited
//! paint properties (`fill`, `stroke`, their opacities, `stroke-width` and
//! the dashes, #3308) go the same way as `color`, so a `<g>`'s shapes paint
//! its animated stroke. A `color` sample is put
//! in the cascade only for a node with an element child (a generated box
//! included) or with a `currentcolor` of its own to show, such as a border
//! that names no colour: a text child takes its colour from its parent's
//! `ComputedStyle` at paint, which the tick already wrote, so a button whose
//! text is its own pays no per-frame restyle for its colour transition.

use servo_arc::Arc as ServoArc;
use style::properties::{
    ComputedValues, Importance, PropertyDeclaration, PropertyDeclarationBlock,
};
use style::values::specified;

use crate::RinchDocument;
use crate::animation::AnimationResult;
use crate::node::{NodeTree, RawNodeId};
use crate::transition::{AnimatableValue, TransitionProperty};

/// One node's samples of the properties that go through the cascade: those
/// of its animations, and those of its transitions, which Stylo cascades
/// above animations (and above `!important`). No property is in both.
#[derive(Default)]
pub(crate) struct CascadeSamples {
    pub(crate) animations: Vec<(TransitionProperty, AnimatableValue)>,
    pub(crate) transitions: Vec<(TransitionProperty, AnimatableValue)>,
}

impl CascadeSamples {
    pub(crate) fn is_empty(&self) -> bool {
        self.animations.is_empty() && self.transitions.is_empty()
    }

    /// Whether a cascade with `other` would give the same style: the same
    /// properties at each level, each at the same computed value. The order
    /// says nothing (a level holds a property once, and the transitions come
    /// out of a hash map).
    fn same_as(&self, other: &Self) -> bool {
        let same = |a: &[(TransitionProperty, AnimatableValue)],
                    b: &[(TransitionProperty, AnimatableValue)]| {
            a.len() == b.len()
                && a.iter()
                    .all(|(p, v)| b.iter().any(|(q, w)| p == q && v.same_computed_value(w)))
        };
        same(&self.animations, &other.animations) && same(&self.transitions, &other.transitions)
    }
}

/// What an element cascaded with animation samples keeps beside its primary
/// style (`Node::base_style`).
pub struct BaseStyle {
    /// Its style by the rules alone, without the samples.
    pub style: ServoArc<ComputedValues>,
    /// The samples its primary style was cascaded with, never empty.
    pub(crate) samples: CascadeSamples,
    /// The animation-clock time (ms) those samples were taken at.
    pub(crate) sampled_at_ms: f64,
}

/// What a node cascaded with samples had before the cascade a sync is about
/// to apply (`Animations::before_change`).
pub(crate) struct BeforeChange {
    /// Its style by the rules alone.
    pub(crate) style: ServoArc<ComputedValues>,
    /// The properties its own transitions had samples of.
    pub(crate) transitions: Vec<TransitionProperty>,
}

impl From<&BaseStyle> for BeforeChange {
    fn from(base: &BaseStyle) -> Self {
        Self {
            style: base.style.clone(),
            transitions: base.samples.transitions.iter().map(|(p, _)| *p).collect(),
        }
    }
}

fn set(
    list: &mut Vec<(TransitionProperty, AnimatableValue)>,
    p: TransitionProperty,
    v: AnimatableValue,
) {
    match list.iter_mut().find(|(q, _)| *q == p) {
        Some(slot) => slot.1 = v,
        None => list.push((p, v)),
    }
}

fn declaration(prop: TransitionProperty, value: &AnimatableValue) -> Option<PropertyDeclaration> {
    match (prop, value) {
        (TransitionProperty::FontSize, AnimatableValue::Float(px)) => {
            Some(PropertyDeclaration::FontSize(specified::FontSize::Length(
                specified::LengthPercentage::Length(specified::NoCalcLength::from_px(px.max(0.0))),
            )))
        }
        (TransitionProperty::Color, AnimatableValue::Color(c)) => Some(PropertyDeclaration::Color(
            specified::ColorPropertyValue(specified::Color::from_absolute_color(
                crate::computed_style::absolute_from_peniko(*c),
            )),
        )),
        (p, v) if p.is_svg() => svg_declaration(p, v),
        _ => None,
    }
}

/// [`declaration`] for SVG's paint properties (#3308), which a `<g>`'s
/// shapes inherit. A paint is built typed (its colour exact); the rest are
/// parsed from their CSS text, as their presentation attributes are, since
/// stylo's specified `Opacity` has no public constructor.
fn svg_declaration(
    prop: TransitionProperty,
    value: &AnimatableValue,
) -> Option<PropertyDeclaration> {
    use crate::computed_style::svg::SvgPaintValue;
    use style::values::generics::svg::{SVGPaint, SVGPaintFallback, SVGPaintKind};
    if let AnimatableValue::SvgPaint(paint) = value {
        let kind = match paint {
            SvgPaintValue::None => SVGPaintKind::None,
            SvgPaintValue::CurrentColor => SVGPaintKind::Color(specified::Color::CurrentColor),
            SvgPaintValue::Color(c) => SVGPaintKind::Color(specified::Color::from_absolute_color(
                crate::computed_style::absolute_from_peniko(*c),
            )),
        };
        let paint = SVGPaint {
            kind,
            fallback: SVGPaintFallback::None,
        };
        return match prop {
            TransitionProperty::Fill => Some(PropertyDeclaration::Fill(Box::new(paint))),
            TransitionProperty::Stroke => Some(PropertyDeclaration::Stroke(Box::new(paint))),
            _ => None,
        };
    }
    // An overshooting easing interpolates past 0, which the non-negative
    // properties reject as text: clamp, as CSS clamps an interpolated value
    // to the property's range (a `calc()` is clamped at its use).
    let lp_from = |v: &crate::computed_style::LengthPercentageValue, floor: f32| {
        use crate::computed_style::LengthPercentageValue as L;
        match *v {
            L::Zero => "0".to_string(),
            L::Length(px) => format!("{}px", px.max(floor)),
            L::Percent(p) => format!("{}%", p.max(floor) * 100.0),
            L::Calc { px, pct } => format!("calc({px}px + {}%)", pct * 100.0),
        }
    };
    let lp = |v: &crate::computed_style::LengthPercentageValue| lp_from(v, 0.0);
    let signed_lp =
        |v: &crate::computed_style::LengthPercentageValue| lp_from(v, f32::NEG_INFINITY);
    let (name, css) = match (prop, value) {
        (TransitionProperty::FillOpacity, AnimatableValue::Float(v)) => {
            ("fill-opacity", v.to_string())
        }
        (TransitionProperty::StrokeOpacity, AnimatableValue::Float(v)) => {
            ("stroke-opacity", v.to_string())
        }
        (TransitionProperty::StrokeWidth, AnimatableValue::LengthPercentage(v)) => {
            ("stroke-width", lp(v))
        }
        (TransitionProperty::StrokeDashoffset, AnimatableValue::LengthPercentage(v)) => {
            ("stroke-dashoffset", signed_lp(v))
        }
        (TransitionProperty::StrokeDasharray, AnimatableValue::DashArray(items)) => (
            "stroke-dasharray",
            if items.is_empty() {
                "none".to_string()
            } else {
                items.iter().map(lp).collect::<Vec<_>>().join(", ")
            },
        ),
        _ => return None,
    };
    crate::svg_hints::parse_declaration(name, &css)
}

/// Whether a sample of `p` goes through the cascade (module doc):
/// `font-size` always; `color` and SVG's inherited paint properties when an
/// element child inherits them (`reaches_children`). SVG's geometry
/// properties (#3308) never: none of them inherits, so a sample written into
/// the node's own style is the whole effect.
fn cascades(p: TransitionProperty, reaches_children: impl FnOnce() -> bool) -> bool {
    match p {
        TransitionProperty::FontSize => true,
        TransitionProperty::Color => reaches_children(),
        p if p.is_svg() => reaches_children(),
        _ => false,
    }
}

/// How often one frame cascades again for samples its own cascade started,
/// ended or replaced. A chain of nested transitions takes one pass a level;
/// what a deeper one still owes stays queued for the next frame.
const MAX_ANIMATED_RECASCADES: usize = 16;

impl RinchDocument {
    /// Bring every style up to date for one frame: the cascade what changed
    /// asks for, then the cascades its animated values owe.
    ///
    /// All of it at one time, as a browser's frame has one. Read afresh by
    /// each step, a running clock moved a sample between the cascade and the
    /// sync, so an `em` stop beside an animated `font-size` never settled and
    /// each frame ran to the limit below (#3917).
    pub(crate) fn resolve_frame_styles(&mut self) {
        let pinned = self.animation_clock_ms;
        self.animation_clock_ms = Some(self.animation_now_ms());
        // The nodes a tick moved a sample on are restyled by the frame's own
        // cascade.
        self.mark_animated_recascade();
        if self.tree.invalidation.styles_dirty {
            self.cascade_and_sync();
        }
        // Then those whose samples that pass started, ended or replaced, so
        // this frame's descendants and `em` lengths already see them. Such a
        // pass can owe another: the value it hands down starts a child's own
        // transition, or moves the base of a child's keyframes, and what it
        // takes away lets the node's own transition start. Each settles what
        // the one before it changed, so the common case is one.
        for _ in 0..MAX_ANIMATED_RECASCADES {
            if self.tree.animations.animated_recascade.is_empty() {
                break;
            }
            self.mark_animated_recascade();
            self.cascade_and_sync();
        }
        self.animation_clock_ms = pinned;
    }

    fn mark_animated_recascade(&mut self) {
        for id in std::mem::take(&mut self.tree.animations.animated_recascade) {
            self.mark_recascade(id);
        }
    }

    fn cascade_and_sync(&mut self) {
        self.resolve_styles();
        self.apply_stylo_styles_to_taffy();
        self.tree.invalidation.styles_dirty = false;
    }

    /// Bring `node_id`'s keyframe stops to the time its cascade samples them
    /// at. The last tick left them at its own, and the sync after the cascade
    /// brings them to this one: an `em` stop beside an animated `font-size`
    /// would differ between the two, and owe a second cascade every frame.
    pub(crate) fn rebase_stops_for_cascade(&mut self, node_id: RawNodeId) {
        let Some(anims) = self.tree.animations.active_animations.get_mut(&node_id) else {
            return;
        };
        let mut anims = std::mem::take(anims);
        let now = self.animation_now_ms();
        {
            let guard = self.tree.guard.read();
            crate::animation::rebase_node_stops(&mut anims, &self.tree, node_id, &guard, now);
        }
        self.tree
            .animations
            .active_animations
            .insert(node_id, anims);
    }

    /// `child` was inserted into `parent`: the first element child makes a
    /// `color` sample one the cascade needs ([`cascades`]). A running one is
    /// cascaded by the next tick; a held one by nothing, so it is queued here.
    ///
    /// Compared as of now, unlike [`Self::animated_cascade_stale`]: the ticks
    /// that went by with no element child queued nothing. So a sample that
    /// moved since its cascade queues the parent too, once for a list built
    /// in one go.
    pub(crate) fn note_animated_colour_insertion(&mut self, parent: RawNodeId, child: RawNodeId) {
        let animations = &self.tree.animations;
        if !(animations.active_animations.contains_key(&parent)
            || animations.active_transitions.contains_key(&parent))
            || !self.tree.nodes[child].is_element()
            || animations.animated_recascade.last() == Some(&parent)
        {
            return;
        }
        let samples = self.cascade_samples(parent, self.animation_now_ms());
        let cascaded_with_them = match &self.tree.nodes[parent].base_style {
            None => samples.is_empty(),
            Some(base) => samples.same_as(&base.samples),
        };
        if !cascaded_with_them {
            self.tree.animations.animated_recascade.push(parent);
        }
    }

    /// The samples of `node_id`'s running `color` / `font-size` transitions
    /// and animations at `now`, the ones the cascade has to see (module doc).
    /// Empty — and cheap — for a node with none.
    ///
    /// A property that an animation gives a value takes no transition's: an
    /// animation started on a property already in transition wins, for the
    /// element and for what inherits from it, and the transition shows again
    /// if the animation goes first (Chrome 159). Stylo's cascade alone would
    /// let the transition win, and the children differ from their parent. So
    /// too where the element's own `!important` value then wins over the
    /// animation (#3958): neither sample is in the cascade.
    pub(crate) fn cascade_samples(&self, node_id: RawNodeId, now: f64) -> CascadeSamples {
        let mut out = CascadeSamples::default();
        let anims = self.tree.animations.active_animations.get(&node_id);
        let trans = self.tree.animations.active_transitions.get(&node_id);
        if anims.is_none() && trans.is_none() {
            return out;
        }
        let mut colour = None;
        let mut wants_colour =
            || *colour.get_or_insert_with(|| self.tree.colour_is_cascaded(node_id));
        if let Some(anims) = anims {
            // Later animations in the list win, as in the composite order.
            for anim in anims {
                if !anim.applies_any(|p| cascades(p, || true)) {
                    continue;
                }
                if let AnimationResult::Values(values) = anim.applied_values_at(now) {
                    for (p, v) in values {
                        if cascades(p, &mut wants_colour) {
                            set(&mut out.animations, p, v);
                        }
                    }
                }
            }
        }
        if let Some(trans) = trans {
            let held = self.tree.animations.held_by_important(node_id, now);
            for (&p, t) in trans {
                if !cascades(p, &mut wants_colour)
                    || out.animations.iter().any(|(q, _)| *q == p)
                    || held.contains(&p)
                {
                    continue;
                }
                if let Some(v) = t.value_at(now) {
                    set(&mut out.transitions, p, v);
                }
            }
        }
        out
    }

    /// `samples` as the declaration blocks Stylo's `AnimationDeclarations`
    /// carries: the animations' and the transitions'.
    pub(crate) fn sample_blocks(
        &self,
        samples: &CascadeSamples,
    ) -> style::properties::AnimationDeclarations {
        let block = |list: &[(TransitionProperty, AnimatableValue)]| {
            let mut pdb = PropertyDeclarationBlock::new();
            for (p, v) in list {
                if let Some(d) = declaration(*p, v) {
                    pdb.push(d, Importance::Normal);
                }
            }
            (!pdb.is_empty()).then(|| ServoArc::new(self.tree.guard.wrap(pdb)))
        };
        style::properties::AnimationDeclarations {
            animations: block(&samples.animations),
            transitions: block(&samples.transitions),
        }
    }

    /// Whether `node_id`'s primary style is out of step with what
    /// [`Self::cascade_samples`] asks of it: its set of samples, or one of
    /// their values, is not what it was cascaded with (#3917).
    ///
    /// Asked for the time of that cascade, not for `now`: what the sync after
    /// it started, ended or replaced is a difference, and the time that went
    /// by between the two is not, or every frame of a running animation would
    /// cascade its node twice.
    pub(crate) fn animated_cascade_stale(&self, node_id: RawNodeId, now: f64) -> bool {
        match &self.tree.nodes[node_id].base_style {
            None => !self.cascade_samples(node_id, now).is_empty(),
            Some(base) => !self
                .cascade_samples(node_id, base.sampled_at_ms)
                .same_as(&base.samples),
        }
    }
}

impl NodeTree {
    /// Whether `node_id` has an element child to inherit its `color`.
    pub(crate) fn colour_reaches_children(&self, node_id: RawNodeId) -> bool {
        self.nodes[node_id]
            .children
            .iter()
            .any(|&c| self.nodes.get(c).is_some_and(|n| n.is_element()))
    }

    /// Whether a `color` sample on `node_id` has to reach the cascade: for a
    /// child, or for a `currentcolor` that its own box shows (#4017).
    fn colour_is_cascaded(&self, node_id: RawNodeId) -> bool {
        self.colour_reaches_children(node_id) || self.box_shows_own_colour(node_id)
    }

    /// Whether the border, outline, background or shadow that `node_id` has
    /// is `currentcolor`, as one is that names no colour.
    fn box_shows_own_colour(&self, node_id: RawNodeId) -> bool {
        let data = self.nodes[node_id].stylo_element_data.borrow();
        let Some(style) = data.as_ref().and_then(|d| d.styles.get_primary()) else {
            return false;
        };
        let (border, outline) = (style.get_border(), style.get_outline());
        [
            (
                border.border_top_style.none_or_hidden(),
                &border.border_top_width,
                &border.border_top_color,
            ),
            (
                border.border_right_style.none_or_hidden(),
                &border.border_right_width,
                &border.border_right_color,
            ),
            (
                border.border_bottom_style.none_or_hidden(),
                &border.border_bottom_width,
                &border.border_bottom_color,
            ),
            (
                border.border_left_style.none_or_hidden(),
                &border.border_left_width,
                &border.border_left_color,
            ),
            (
                outline.outline_style.none_or_hidden(),
                &outline.outline_width,
                &outline.outline_color,
            ),
        ]
        .iter()
        .any(|(none, width, colour)| !none && colour.is_currentcolor() && width.0.to_f32_px() > 0.0)
            || style.get_background().background_color.is_currentcolor()
            || style
                .get_effects()
                .box_shadow
                .0
                .iter()
                .any(|shadow| shadow.base.color.is_currentcolor())
    }

    /// The nodes whose running transitions a tick moves through the cascade:
    /// a `font-size` one, or a `color` one with an element child. Read before
    /// the tick, so the frame that finishes one is among them — its restyle
    /// drops the samples from the cascade. The tick puts them on
    /// [`Animations::animated_recascade`](crate::Animations::animated_recascade), which the next `resolve_layout`
    /// cascades, whoever called the tick. One that an animation hides is not
    /// moved.
    pub(crate) fn transition_cascade_nodes(&self, now_ms: f64) -> Vec<RawNodeId> {
        let hidden = self.animations.all_hidden_transitions(now_ms);
        self.animations
            .active_transitions
            .iter()
            .filter(|(id, props)| {
                self.nodes.contains(**id)
                    && hidden
                        .shown(**id, props)
                        .any(|p| cascades(p, || self.colour_is_cascaded(**id)))
            })
            .map(|(id, _)| *id)
            .collect()
    }

    /// The animation twin of [`Self::transition_cascade_nodes`], for the
    /// animations a tick can move (not paused, not settled: their sample is
    /// constant and the cascade that wrote it already put it in the cascade).
    /// Read before the tick too: the one that finishes a filling animation
    /// settles it, and that tick's sample, the fill, is not yet in the
    /// cascade (#3912).
    pub(crate) fn animation_cascade_nodes(&self) -> Vec<RawNodeId> {
        self.animations
            .active_animations
            .iter()
            .filter(|(id, anims)| {
                self.nodes.contains(**id)
                    && anims.iter().any(|a| {
                        !a.is_paused()
                            && !a.settled
                            && a.applies_any(|p| cascades(p, || self.colour_is_cascaded(**id)))
                    })
            })
            .map(|(id, _)| *id)
            .collect()
    }
}

impl RinchDocument {
    /// Whether `node_id` or an element above it was cascaded with samples
    /// (`Node::base_style`), so a colour change the cascade finds on it can be
    /// a frame of a running `color` transition or animation.
    pub(crate) fn colour_is_moving(&self, node_id: RawNodeId) -> bool {
        let mut cur = Some(node_id);
        while let Some(id) = cur {
            let Some(node) = self.tree.nodes.get(id) else {
                return false;
            };
            if !node.is_element() {
                return false;
            }
            if node.base_style.is_some() {
                return true;
            }
            cur = node.parent;
        }
        false
    }
}
