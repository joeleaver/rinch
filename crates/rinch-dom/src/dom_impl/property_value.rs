//! What a property's value is, and what decides it
//! ([`RinchDocument::property_value`], #3921).

use super::RinchDocument;
use crate::animation::AnimationResult;
use crate::animation::visible::presented;
use crate::computed_style::DisplayValue;
use crate::node::{Node, RawNodeId};
use crate::transition::{
    AnimatableValue, TransitionProperty, animated_inherited_visibility, apply_value_to_style,
    visibility_is_inherited,
};

/// A property's value on a node, without and with its animations
/// ([`RinchDocument::property_value`]).
#[derive(Clone, Debug)]
pub struct PropertyValue {
    /// The node's own value: what the style rules, its `style` attribute and
    /// inheritance give it, with none of its animations and transitions. An
    /// inherited value is the one its parent has, animations included.
    pub own: AnimatableValue,
    /// The value the node is laid out and drawn with, its animations and
    /// transitions included. A table adjusts its cells: this has the share of
    /// a collapsed border the cell draws, and in `padding-top` the room
    /// `vertical-align` puts above the content, where [`Self::own`] has what
    /// was declared.
    pub current: AnimatableValue,
    /// What gives it [`Self::current`].
    pub source: PropertyValueSource,
}

/// What decides a property's value ([`PropertyValue::source`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyValueSource {
    /// The node's own value: nothing animates the property now, or the value
    /// comes from an `!important` declaration, which wins over an animation.
    /// (An `em` length still moves with an animated `font-size`, and then
    /// differs from [`PropertyValue::own`].) A finished animation that does
    /// not fill forwards, and one still in its delay that does not fill
    /// backwards, decide nothing.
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
    /// The value of `property` on `node`: its own, the one the last frame
    /// drew, and what decides that one.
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
    /// # doc.tick_animations();
    /// # doc.resolve_layout(800.0, 600.0);
    /// // In a frame 200 ms after it started:
    /// let opacity = doc.property_value(node.0, TransitionProperty::Opacity).unwrap();
    /// assert!(matches!(opacity.own, AnimatableValue::Float(1.0)));
    /// assert!(matches!(opacity.current, AnimatableValue::Float(0.0)));
    /// assert_eq!(opacity.source, PropertyValueSource::EndedAnimation);
    /// ```
    ///
    /// Of several animations of the property the last in the
    /// `animation-name` list that has a value now decides, and any animation
    /// comes before a transition. An `!important` declaration of the node
    /// comes before its animations.
    ///
    /// The answer is about the last frame: the last tick
    /// ([`Self::tick_transitions`], [`Self::tick_animations`]) and the
    /// [`Self::resolve_layout`] after it. A class set since is not seen yet,
    /// and an animation whose time ran out is over with the tick that ends
    /// it. An element that is not rendered (`display: none`, or inside one)
    /// has no animations, so its own value is its current one. Only `node`'s
    /// own property is looked at; an ancestor's `opacity` says nothing here.
    ///
    /// `None` for a node that was removed, for one without a style (a text
    /// node, one not laid out yet), for [`TransitionProperty::All`], and where
    /// the node's value is not one that can be animated: a gradient
    /// `background`, an SVG property off an SVG element.
    pub fn property_value(
        &self,
        node: RawNodeId,
        property: TransitionProperty,
    ) -> Option<PropertyValue> {
        // The id is the caller's: its node may be freed, or be out of the
        // document with the style it last had.
        if !self.is_in_document(node) {
            return None;
        }
        let n = self.tree.nodes.get(node)?;
        let own = self.own_value(n, property)?;
        let rendered = n.computed_style.display != DisplayValue::None
            && Self::ancestors_are_rendered(&self.tree, node, &[]);
        if !rendered {
            return Some(PropertyValue {
                current: own.clone(),
                own,
                source: PropertyValueSource::Own,
            });
        }
        // Read from the style paint and layout read, never worked out again.
        let current = presented(&n.computed_style, property)?;
        let source = self.deciding(n, property, &own, &current);
        Some(PropertyValue {
            own,
            current,
            source,
        })
    }

    /// `property` as the rules, the `style` attribute and inheritance give it
    /// to `n` ([`PropertyValue::own`]).
    fn own_value(&self, n: &Node, property: TransitionProperty) -> Option<AnimatableValue> {
        // An inherited `visibility` is handed down past the cascade (#759).
        if property == TransitionProperty::Visibility
            && n.stylo_element_data.borrow().is_some()
            && visibility_is_inherited(&self.tree, n.id)
            && let Some(held) =
                animated_inherited_visibility(&self.tree, n.id, self.animation_now_ms(), &[])
        {
            return Some(AnimatableValue::Visibility(held));
        }
        let data = n.stylo_element_data.borrow();
        let shown = data.as_ref()?.styles.get_primary()?;
        // Beside samples in the cascade, the rules' own style is kept apart.
        let rules = n.base_style.as_ref().map_or(shown, |base| &base.style);
        presented(&self.converted_style(n.id, rules), property)
    }

    /// What gave `n` the value `current` of `property`.
    fn deciding(
        &self,
        n: &Node,
        property: TransitionProperty,
        own: &AnimatableValue,
        current: &AnimatableValue,
    ) -> PropertyValueSource {
        let now = self.animation_now_ms();
        let animations = &self.tree.animations;
        let of_node = animations.active_animations.get(&n.id);
        for a in of_node.into_iter().flatten().rev() {
            if !a.animates(property) {
                continue;
            }
            if a.is_overridden(property) {
                // Its value hides a transition's, and is not shown itself.
                match a.values_at(now) {
                    AnimationResult::Values(_) => return PropertyValueSource::Own,
                    // Over, and the tick that shows a transition again is due.
                    AnimationResult::Complete if current.same_computed_value(own) => {
                        return PropertyValueSource::Own;
                    }
                    AnimationResult::Complete | AnimationResult::NoValues => continue,
                }
            }
            match a.values_at(now) {
                AnimationResult::Values(values) => {
                    let Some((_, end)) = values.into_iter().rfind(|(p, _)| *p == property) else {
                        continue;
                    };
                    // Over on the clock, but maybe not on screen yet: the tick
                    // that draws the end settles it, and a cascade that
                    // started it past its end drew the end at once.
                    let is_drawn = || {
                        let mut style = (*n.computed_style).clone();
                        apply_value_to_style(&mut style, property, &end);
                        presented(&style, property).is_some_and(|v| v.same_computed_value(current))
                    };
                    return if a.has_ended(now) && (a.settled || is_drawn()) {
                        PropertyValueSource::EndedAnimation
                    } else {
                        PropertyValueSource::Animation
                    };
                }
                // Over without a fill, its last sample on screen until the
                // tick that takes it away.
                AnimationResult::Complete if !current.same_computed_value(own) => {
                    return PropertyValueSource::Animation;
                }
                AnimationResult::Complete | AnimationResult::NoValues => {}
            }
        }
        let transitions = animations.active_transitions.get(&n.id);
        if transitions.is_some_and(|t| t.contains_key(&property)) {
            PropertyValueSource::Transition
        } else {
            PropertyValueSource::Own
        }
    }
}

#[cfg(test)]
#[path = "property_value_tests.rs"]
mod tests;
