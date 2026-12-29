//! What a property's value is, and what decides it
//! ([`RinchDocument::property_value`], #3921).

use style::properties::ComputedValues;

use super::RinchDocument;
use crate::animation::AnimationResult;
use crate::animation::keyframes::base_style_value;
use crate::computed_style::ComputedStyle;
use crate::node::RawNodeId;
use crate::transition::{AnimatableValue, TransitionProperty};

/// A property's value on a node, without and with its animations
/// ([`RinchDocument::property_value`]).
#[derive(Clone, Debug)]
pub struct PropertyValue {
    /// The node's own value: what the style rules, its `style` attribute and
    /// inheritance give it, with none of its animations and transitions. An
    /// inherited value is the one its parent has, animations included.
    pub own: AnimatableValue,
    /// The value it has now, its animations and transitions included.
    pub current: AnimatableValue,
    /// What gives it [`Self::current`].
    pub source: PropertyValueSource,
}

/// What decides a property's value ([`PropertyValue::source`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyValueSource {
    /// The node's own value: nothing animates the property now. (An `em`
    /// length still moves with an animated `font-size`, and then differs
    /// from [`PropertyValue::own`].) A finished
    /// animation that does not fill forwards, and one still in its delay that
    /// does not fill backwards, decide nothing.
    Own,
    /// A CSS transition.
    Transition,
    /// A CSS animation that is not over: running, paused, or holding its
    /// first keyframe through its delay.
    Animation,
    /// A CSS animation that is over and holds its last value
    /// (`animation-fill-mode: forwards` or `both`).
    EndedAnimation,
}

impl RinchDocument {
    /// The value of `property` on `node`: its own, the one it has at the
    /// animation clock's time ([`Self::animation_now_ms`]), and what decides
    /// that one.
    ///
    /// This tells an element an entrance animation has left invisible from
    /// one that is invisible by its own style, or that is only passing
    /// through:
    ///
    /// ```
    /// # use rinch_dom::RinchDocument;
    /// use rinch_core::dom::{DomContent, DomTree};
    /// use rinch_dom::PropertyValueSource;
    /// use rinch_dom::transition::{AnimatableValue, TransitionProperty};
    ///
    /// # let mut doc = RinchDocument::new();
    /// # doc.set_animation_clock_ms(Some(0.0));
    /// doc.load_css(
    ///     "@keyframes leave { to { opacity: 0 } }
    ///      .gone { animation: leave 100ms forwards }",
    /// );
    /// # let node = doc.create_element("div");
    /// # doc.set_attribute(node, "class", "gone");
    /// # let body = doc.body();
    /// # doc.append_child(body, node);
    /// # doc.resolve_layout(800.0, 600.0);
    /// # doc.advance_animation_clock_ms(200.0);
    /// // 200 ms after it started:
    /// let opacity = doc.property_value(node.0, TransitionProperty::Opacity).unwrap();
    /// assert!(matches!(opacity.own, AnimatableValue::Float(1.0)));
    /// assert!(matches!(opacity.current, AnimatableValue::Float(0.0)));
    /// assert_eq!(opacity.source, PropertyValueSource::EndedAnimation);
    /// ```
    ///
    /// Of several animations of the property the last in the
    /// `animation-name` list that has a value now decides, and any animation
    /// comes before a transition. The styles are those of the last
    /// [`Self::resolve_layout`]: a class or a `style` set since is not seen
    /// yet. Only `node`'s own property is looked at; an ancestor's `opacity`
    /// says nothing here.
    ///
    /// `None` for a node without a style (a text node, one not laid out yet),
    /// for [`TransitionProperty::All`], and where the node's own value is not
    /// one that can be animated: a gradient `background`, an SVG property off
    /// an SVG element.
    pub fn property_value(
        &self,
        node: RawNodeId,
        property: TransitionProperty,
    ) -> Option<PropertyValue> {
        let n = self.tree.nodes.get_live(node)?;
        let data = n.stylo_element_data.borrow();
        let shown = data.as_ref()?.styles.get_primary()?;
        // Beside samples in the cascade, the rules' own style is kept apart.
        let base = n.base_style.as_ref().map(|b| &b.style);
        let own = self.value_in(node, base.unwrap_or(shown), property)?;
        let now = self.animation_now_ms();
        let animations = &self.tree.animations;

        let deciding = animations
            .active_animations
            .get(&node)
            .into_iter()
            .flatten()
            .rev()
            .filter(|a| a.animates(property))
            .find_map(|a| {
                let AnimationResult::Values(values) = a.values_at(now) else {
                    return None;
                };
                // The last one a keyframe declares wins, as it is applied.
                let (_, value) = values.into_iter().rfind(|(p, _)| *p == property)?;
                let source = if a.has_ended(now) {
                    PropertyValueSource::EndedAnimation
                } else {
                    PropertyValueSource::Animation
                };
                Some((value, source))
            });
        let transition = || {
            let running = animations.active_transitions.get(&node)?.get(&property)?;
            Some((running.value_at(now)?, PropertyValueSource::Transition))
        };
        let (current, source) = match deciding.or_else(transition) {
            Some(animated) => animated,
            // An `em` length follows an animated `font-size`.
            None if base.is_some() => (
                self.value_in(node, shown, property)?,
                PropertyValueSource::Own,
            ),
            None => (own.clone(), PropertyValueSource::Own),
        };
        Some(PropertyValue {
            own,
            current,
            source,
        })
    }

    /// `property` in `values`, a Stylo style of `node`: its `computed_style`
    /// holds the last samples.
    fn value_in(
        &self,
        node: RawNodeId,
        values: &ComputedValues,
        property: TransitionProperty,
    ) -> Option<AnimatableValue> {
        let mut style = ComputedStyle::from_stylo(values);
        self.apply_own_declarations(node, values, &mut style);
        match property {
            TransitionProperty::Visibility => Some(AnimatableValue::Visibility(style.visibility)),
            p => base_style_value(&style, p),
        }
    }
}
