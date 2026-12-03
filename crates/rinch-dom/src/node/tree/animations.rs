//! [`Animations`], the `NodeTree::animations` group of per-document state.

use crate::animation::types::ActiveAnimation;
use crate::node::RawNodeId;
use crate::transition::ActiveTransition;
use crate::transition::TransitionProperty;
use std::collections::HashMap;

/// Running CSS transitions and animations, and the nodes they restyle.
///
/// A field group of [`NodeTree`](crate::NodeTree), reached as `tree.animations`.
pub struct Animations {
    /// Active CSS transitions per node, keyed by property.
    pub active_transitions: HashMap<RawNodeId, HashMap<TransitionProperty, ActiveTransition>>,
    /// Active CSS animations per node — **paused and filling ones included**,
    /// because their constant samples are still written into `computed_style`
    /// on every cascade. So "is this map non-empty" is not "does anything need
    /// another frame"; that is [`NodeTree::has_running_animations`](crate::NodeTree::has_running_animations) (#763,
    /// #782). A finished animation **without** a fill is not here: it is in
    /// [`Self::finished_animations`].
    pub active_animations: HashMap<RawNodeId, Vec<ActiveAnimation>>,
    /// Finished `@keyframes` animations that do not fill forwards
    /// (`animation-fill-mode: none` / `backwards`, #783), kept per node as
    /// markers with no effect.
    ///
    /// The cascade looks an animation up by name in both maps
    /// ([`crate::animation::start_animations`]), so finding one here keeps a
    /// still-declared animation from starting again from t=0 — a browser does
    /// not replay it on an unrelated restyle, a pause or a theme change. A
    /// restyle that gives it more iterations moves it back to
    /// [`Self::active_animations`]; one that drops its name drops it.
    ///
    /// **Its own map, so that a tick never walks it** (review of #2000): a
    /// list of rows with a one-shot entrance animation leaves one marker per
    /// row for the rows' lives, and when they sat in `active_animations` every
    /// frame of an unrelated spinner cloned all of them (2000 rows: 0.003 ms →
    /// ~5 ms per tick, debug). Nothing here writes a sample, so nothing reads
    /// it but the cascade.
    pub finished_animations: HashMap<RawNodeId, Vec<ActiveAnimation>>,
    /// Nodes on which a tick has just **finished** an animation that does not
    /// fill forwards (`animation-fill-mode: none` / `backwards`, #783).
    ///
    /// `animation::tick_animations` pushes the node and moves the entry to
    /// [`Self::finished_animations`] as a finished marker
    /// ([`ActiveAnimation::settled`]); `computed_style` still
    /// holds the last sample, and only a cascade knows the values underneath
    /// it. `RinchDocument::tick_animations` restyles each node pushed here (its
    /// originator, for a generated box), and that cascade reads the list for
    /// one more thing: the change from the last sample back to the cascaded
    /// value is not a style change a `transition` starts from —
    /// css-transitions-1's before-change style is the one *updated to the
    /// current time*, at which the animation has no effect. The cascade
    /// clears the list when it is done.
    pub ended_animations: Vec<RawNodeId>,
    /// Whether transitions are armed (false until the first layout completes).
    ///
    /// **Transitions only** (issue #762). `@keyframes` animations do not read
    /// it: an animation has no before-change style to be wrong about, so it
    /// runs on the very first frame the element exists, as in a browser.
    /// Style resolution does **not** read it (#1247): it used to, as a "has
    /// the first layout happened" proxy that chose the whole-document walk
    /// for every resolve and insertion before the first layout.
    pub transitions_enabled: bool,
    /// Nodes whose last cascade did not see the `color` / `font-size`
    /// samples they have now — a transition or animation the same pass started
    /// or ended (#777, #787) — and the nodes a tick moved such a sample on.
    /// `resolve_layout` cascades them once more before the frame is laid out,
    /// so the frame that starts a transition already hands its start value
    /// down, and every tick's value reaches what inherits it.
    pub animated_recascade: Vec<RawNodeId>,
}

impl Animations {
    /// The state of a new document.
    pub fn new() -> Self {
        Self {
            active_transitions: HashMap::new(),
            active_animations: HashMap::new(),
            finished_animations: HashMap::new(),
            ended_animations: Vec::new(),
            transitions_enabled: false,
            animated_recascade: Vec::new(),
        }
    }
}

impl Default for Animations {
    fn default() -> Self {
        Self::new()
    }
}
