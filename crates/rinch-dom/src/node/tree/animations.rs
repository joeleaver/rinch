//! [`Animations`], the `NodeTree::animations` group of per-document state.

use crate::animation::types::ActiveAnimation;
use crate::node::RawNodeId;
use crate::style_resolution::BeforeChange;
use crate::transition::ActiveTransition;
use crate::transition::TransitionProperty;
use std::collections::{HashMap, HashSet};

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
    /// The nodes with an active animation that sets `visibility`, and until
    /// the next cascade those that had one: each hands its value down to what
    /// inherits it (#3971). Empty when nothing animates `visibility`.
    pub(crate) visibility_animated: HashSet<RawNodeId>,
    /// The nodes the last cascades gave a `visibility` that is not the one
    /// they showed, without cascading their children: those still have the
    /// value shown, and are handed the new one by the next sync (#4018).
    pub(crate) visibility_moved_alone: Vec<RawNodeId>,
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
    /// samples they have now — a transition or animation the same pass started,
    /// ended or replaced (#777, #787, #3917) — and the nodes a tick moved such
    /// a sample on. `resolve_layout` cascades them again before the frame is
    /// laid out, until none is left (`resolve_frame_styles`),
    /// so the frame that starts a transition already hands its start value
    /// down, and every tick's value reaches what inherits it.
    pub animated_recascade: Vec<RawNodeId>,
    /// What the rules alone gave each node before the cascade a sync is about
    /// to apply, for a node cascaded with samples (`Node::base_style`) then or
    /// now: the style its transitions compare against (#3919). `None` for one
    /// that had no samples before, whose `computed_style` is that style. Empty
    /// between frames, and for a node without samples.
    pub(crate) before_change: HashMap<RawNodeId, Option<BeforeChange>>,
    /// The nodes this cascade gave a style again by the rules they had, once
    /// one above them was cascaded with samples: all that reached them is
    /// what they inherit, so a sample can be the whole of the change
    /// (`taffy_sync::after_change`, #3971). Empty between frames, and in a
    /// document whose animations stay out of the cascade.
    pub(crate) recascaded: HashSet<RawNodeId>,
    /// The nodes whose samples the last tick wrote (or whose animation it
    /// ended): those it judged would be drawn differently (#3318). The rest
    /// kept the frame on screen, so what follows a tick — the text-measure
    /// and colour bookkeeping, the inherited recascade — is owed only here.
    pub ticked: Vec<RawNodeId>,
    /// When the running animations next need a tick, on the animation clock
    /// (ms), as the last tick found it (#3318): the soonest time at which a
    /// node's drawn output changes or an animation reaches a boundary (the
    /// end of its delay, an iteration or its active duration). `None` when
    /// nothing runs. The shell sleeps until then instead of ticking at the
    /// display's rate (`crate::animation::schedule`).
    pub next_tick_due_ms: Option<f64>,
    /// The transition twin of [`Self::ticked`] (#3344): the nodes whose
    /// transition samples the last `tick_transitions` wrote, or whose
    /// transition it ended. A transition whose sample would be drawn as the
    /// frame on screen is not written, and its node is not here.
    pub transitions_ticked: Vec<RawNodeId>,
    /// The transition twin of [`Self::next_tick_due_ms`] (#3344): when the
    /// running transitions next change what is drawn, or one of them begins
    /// or ends, as the last `tick_transitions` found it. `None` when none
    /// runs. One that an animation hides (#3971) counts with its end alone,
    /// and a cascade that uncovers one makes this the time it does.
    pub transitions_due_ms: Option<f64>,
    /// How far an animated position may drift, in device pixels, before the
    /// change is drawn ([`crate::animation::visible::DEFAULT_TOLERANCE_PX`]);
    /// `0` draws every change.
    pub motion_tolerance_px: f32,
}

impl Animations {
    /// The state of a new document.
    pub fn new() -> Self {
        Self {
            active_transitions: HashMap::new(),
            active_animations: HashMap::new(),
            finished_animations: HashMap::new(),
            visibility_animated: HashSet::new(),
            visibility_moved_alone: Vec::new(),
            ended_animations: Vec::new(),
            transitions_enabled: false,
            animated_recascade: Vec::new(),
            before_change: HashMap::new(),
            recascaded: HashSet::new(),
            ticked: Vec::new(),
            next_tick_due_ms: None,
            transitions_ticked: Vec::new(),
            transitions_due_ms: None,
            motion_tolerance_px: crate::animation::visible::DEFAULT_TOLERANCE_PX,
        }
    }
}

impl Default for Animations {
    fn default() -> Self {
        Self::new()
    }
}
