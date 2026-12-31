//! The canvas's `fit_on_mount` (#4011): the whole rule is here.
//!
//! A canvas is first laid out at a size nobody promised: a window mounts at
//! the size it asked for and may be given another one, before or after its
//! first frame. So a graph nobody has touched is fitted again whenever its
//! canvas is resized, however late; once someone touches the view or the graph,
//! nothing moves the view by itself.
//!
//! Any press on the canvas is a touch, and is heard before it is delivered: what
//! it sets off (an inspector opened by a selection) may resize the canvas while
//! the button is held, and a refit would take the node from under the pointer.

use rinch_core::untracked;
use rinch_graph_core::{NodeId, Rect, Size};

use super::GraphView;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum MountFit {
    /// Not asked for, or over.
    #[default]
    Off,
    /// The canvas has had no size yet.
    Waiting,
    /// Fitted to this rectangle (graph space), and nothing touched since.
    Following(Rect),
}

impl<N: Clone + 'static, P: Clone + 'static, E: Clone + 'static> GraphView<N, P, E> {
    /// The canvas was measured. Refits for a new size only, not for a move.
    pub(crate) fn canvas_resized(&self, size: Size) {
        untracked(|| {
            let canvas = self.i().canvas_size;
            let changed = canvas.get() != size;
            canvas.set_if_changed(size);
            let due = match self.i().mount_fit.get() {
                MountFit::Off => false,
                MountFit::Waiting => true,
                MountFit::Following(_) => changed,
            };
            if due && size.width > 0.0 && size.height > 0.0 {
                self.fit_mounted();
            }
        });
    }

    /// A node's size (graph space) when it is first measured. `painted` is its
    /// box divided by the zoom. The canvas may have fitted since that box was
    /// painted, at another zoom: then it is the size as laid out. The web gives
    /// that one in whole pixels, so it is taken only when the two differ by
    /// more than such rounding. The next measurement is at the new zoom.
    pub(crate) fn first_node_size(&self, painted: Size, laid_out: Option<Size>) -> Size {
        let rounds_to = |s: &Size| {
            (s.width - painted.width).abs() < 1.0 && (s.height - painted.height).abs() < 1.0
        };
        match laid_out {
            Some(s) if self.i().mount_fit.get() != MountFit::Off && !rounds_to(&s) => s,
            _ => painted,
        }
    }

    /// A node was measured for the first time. The canvas is measured before
    /// its nodes, so the first fit had this one as a point. While the fit
    /// follows, every node was there at the mount: adding one ends it.
    pub(crate) fn node_measured(&self, node: NodeId) {
        untracked(|| {
            if let MountFit::Following(fitted) = self.i().mount_fit.get()
                && let Some(rect) = self.node_rect(node)
                && fitted.union(&rect) != fitted
            {
                self.fit_mounted();
            }
        });
    }

    fn fit_mounted(&self) {
        let bounds = self.content_bounds();
        // Before the write: an effect it runs may touch the view.
        let following = MountFit::Following(bounds.unwrap_or_default());
        self.i().mount_fit.set(following);
        if let Some(viewport) = self.fitted_viewport(bounds) {
            self.i().viewport.set_if_changed(viewport);
        }
    }

    /// The graph changed. Before the first fit that is still the graph being
    /// loaded, and the fit takes it in.
    pub(crate) fn graph_touched(&self) {
        if matches!(self.i().mount_fit.get(), MountFit::Following(_)) {
            self.i().mount_fit.set(MountFit::Off);
        }
    }

    /// A press landed on the canvas, on anything in it, and nobody has been
    /// given it yet.
    pub(crate) fn canvas_pressed(&self) {
        self.view_touched();
    }

    /// Someone set the view: it is theirs, fitted yet or not.
    pub(super) fn view_touched(&self) {
        self.i().mount_fit.set(MountFit::Off);
    }
}
