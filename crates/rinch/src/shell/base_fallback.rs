//! The GPU window's frame with `GameViewport`s as split base layers, and its
//! fallback when a base split is refused (#1866, R1; Joe 2026-10-27).
//!
//! `ShellWindow::paint_gpu` builds each frame through [`BaseFallback::build`]:
//! with the viewports named to paint as base layers, the frame is built once;
//! if paint refused one of them (`RinchApp::take_base_split_refused`: a
//! group effect, a rotation or skew, an overlap, the memory cap, a taint),
//! the window switches to the layered path (`fall_back`: the games as layers
//! under the UI) and the frame is built again, **in full**, with nothing
//! split. The first build consumed the frame's damage (its dirty lists and
//! `scene_dirty`), so a second build left to its own damage would be
//! `Unchanged` and the change lost (#1883 review, D1). The window then stays
//! layered for as long as something refuses the split (#3929): each layered
//! paint asks (`RinchApp::set_base_probe`), so a reason that lasts costs one
//! refusal, and the split is back [`BASE_SETTLE_FRAMES`] frames after a paint
//! shows that it went. A partial paint cannot always tell (the memory cap);
//! the frame after it is then built in full, at most once in
//! [`BASE_FALLBACK_FRAMES`] frames, whatever the reasons and the changes.
//!
//! The first frame that splits base viewports after one that did not (the
//! fallback's end, or the window's first) is built in full too. On a
//! transparent window the UI texture's base is transparent with layers and
//! without, so the renderer does not ask for one; a partial frame that does
//! not reach a viewport neither splits nor refuses it, the layers are gone,
//! and the viewport showed the layered UI texture's hole with no game behind
//! it until something repainted it (#1883 verification, D2).
use std::collections::HashMap;

use crate::app::RinchApp;
use crate::split_frame::SplitChange;
use rinch_dom::paint::BaseViewport;
use rinch_dom::perf::FullRepaintReason;

/// Frames the GPU window stays layered at first after nothing refuses the
/// split any more: a reason that flickers does not build every other frame
/// twice.
pub(crate) const BASE_SETTLE_FRAMES: u32 = 10;

/// The most it stays layered then. The wait doubles up to this each time the
/// split is refused again within this many frames of coming back. Also the
/// fewest frames between two that are built in full only to learn whether a
/// reason still stands.
pub(crate) const BASE_FALLBACK_FRAMES: u32 = 120;

/// The fallback's state.
#[derive(Default)]
pub(crate) struct BaseFallback {
    /// The games are layers under the UI: a split was refused.
    layered: bool,
    /// Frames since nothing refuses the split, while layered.
    clear: u32,
    /// How many of them to wait for.
    wait: u32,
    /// Frames since the split was last tried again.
    split_for: u32,
    /// The last frame split its base viewports (named them and none was
    /// refused).
    based: bool,
    /// Frames until one may again be built in full to judge the reasons,
    /// counted from the last that was, a refused one's included.
    judge_in: u32,
    /// The viewports the last layered frame asked about.
    asked: Option<HashMap<String, BaseViewport>>,
}

impl BaseFallback {
    /// Whether this frame may split its `GameViewport`s. Call once a frame,
    /// before [`Self::build`].
    pub(crate) fn try_split(&mut self, app: &RinchApp) -> bool {
        if self.layered {
            if app.base_split_blocked().is_some() {
                self.clear = 0;
                return false;
            }
            self.clear += 1;
            if self.clear <= self.wait {
                return false;
            }
            self.layered = false;
            self.split_for = 0;
        }
        self.split_for = self.split_for.saturating_add(1);
        true
    }

    /// Build `app`'s frame. `bases` are the viewports with a game to show
    /// (`None`: there are none), split when [`Self::try_split`] said so and
    /// only asked about otherwise; `split` is whether the frame may split at
    /// all; `target` is the renderer's `ui_invalid_reason`. On a refusal
    /// `fall_back` switches the renderer to the layered path and the frame is
    /// built again, in full. The frame to present is `app.last_gpu_frame()`;
    /// the split change to apply is returned (the second build's, on a
    /// refusal, which drops every kept slice).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build(
        &mut self,
        app: &mut RinchApp,
        scale: f64,
        size: (u32, u32),
        bases: Option<HashMap<String, BaseViewport>>,
        split: bool,
        target: Option<FullRepaintReason>,
        fall_back: impl FnOnce(),
    ) -> Option<SplitChange> {
        let use_base = bases.is_some() && !self.layered;
        let probe = bases.is_some() && self.layered;
        if probe {
            self.note_games(app, &bases);
        }
        self.judge_in = self.judge_in.saturating_sub(1);
        let judge = probe && target.is_none() && self.judge_in == 0 && app.base_split_in_doubt();
        if judge {
            self.judge_in = BASE_FALLBACK_FRAMES;
        }
        // Entering the split path: every viewport must be painted, and split,
        // this frame (D2).
        let target = if (use_base && !self.based) || judge {
            Some(FullRepaintReason::Invalidated)
        } else {
            target
        };
        // What a layered frame, or one that is refused below, asks about.
        if bases != self.asked {
            self.asked.clone_from(&bases);
        }
        rinch_dom::paint::set_base_viewports(bases);
        rinch_dom::paint::set_bases_probed(probe);
        app.set_base_probe(probe);
        let _ = rinch_dom::paint::take_base_refused();
        app.set_split_enabled(split);
        let mut change = app.build_gpu_frame_split(scale, size, target).1;
        self.based = use_base;
        if use_base && app.take_base_split_refused(scale, size) {
            self.based = false;
            fall_back();
            app.set_split_enabled(false);
            app.set_base_probe(true);
            rinch_dom::paint::set_bases_probed(true);
            change = app
                .build_gpu_frame_split(scale, size, Some(FullRepaintReason::Invalidated))
                .1;
            self.refused(app.base_split_blocked());
        }
        rinch_dom::paint::set_base_viewports(None);
        rinch_dom::paint::set_bases_probed(false);
        change
    }

    /// Tell `app` when what a layered frame is to ask about changed with no
    /// damage to say so: a game that came or went, or one whose frames have
    /// another size.
    fn note_games(&self, app: &mut RinchApp, bases: &Option<HashMap<String, BaseViewport>>) {
        let (Some(was), Some(now)) = (&self.asked, bases) else {
            return app.base_games_changed(true);
        };
        let sizes = |v: &BaseViewport| (v.extents, v.letterbox);
        if was.len() != now.len() || was.keys().any(|name| !now.contains_key(name)) {
            app.base_games_changed(true);
        } else if was.iter().any(|(name, v)| sizes(v) != sizes(&now[name])) {
            app.base_games_changed(false);
        }
    }

    /// The split was refused, for the reason `why` as the layered paint found
    /// it.
    fn refused(&mut self, why: Option<&'static str>) {
        // Soon after it came back: the same reason, or one that comes and
        // goes. It is said once.
        let again = self.wait > 0 && self.split_for <= BASE_FALLBACK_FRAMES;
        self.wait = if again {
            (self.wait * 2).min(BASE_FALLBACK_FRAMES)
        } else {
            BASE_SETTLE_FRAMES
        };
        self.layered = true;
        self.clear = 0;
        // The frame that was refused has just been built in full, which judged
        // every reason: the next such frame is as far off as after any other
        // (#3986). A cap that lifts meanwhile is noticed within the same time.
        self.judge_in = BASE_FALLBACK_FRAMES;
        #[cfg(debug_assertions)]
        if !again {
            tracing::debug!(
                "rinch: a GameViewport cannot be split as the base layer ({}); its game is \
                 composited as a layer until that ends (#1866)",
                why.unwrap_or("not found again")
            );
        }
        #[cfg(not(debug_assertions))]
        let _ = why;
    }
}

/// A CPU `GameViewport` frame as the split path uploads it
/// (`SplitFrame::upload_split_frames`): shared, not copied, and marked new
/// only when it is (`collect_surface_frames_shared`'s flag), so an unchanged
/// game frame is not uploaded again.
pub(crate) fn pending_base_frame(
    id: usize,
    pixels: &std::sync::Arc<Vec<u8>>,
    (width, height): (u32, u32),
    fresh: bool,
) -> crate::split_frame::PendingFrame {
    (
        id,
        rinch_dom::paint::SurfacePixelData {
            data: std::sync::Arc::clone(pixels),
            width,
            height,
            opaque: false,
        },
        fresh,
    )
}
