//! The scroll snapping fixture the gesture tests share (#3630): the design
//! note's 300x200 scroller (`docs/design/scroll-snap.md`) holding blocks 100,
//! 150, 80, 300, 120, 100 and 100 px tall (starts 0, 100, 250, 330, 630, 750,
//! 850; range 0..=750), driven through `handle_event` and `AboutToWait` turns
//! with the document clock pinned and stepped 10 ms a frame.

use super::*;
use winit::event::MouseScrollDelta;

pub(super) const VP: (u32, u32) = (800, 600);
pub(super) const FRAME_MS: f64 = 10.0;
const T0: f64 = 1_000_000.0;
pub(super) const HEIGHTS: [u32; 7] = [100, 150, 80, 300, 120, 100, 100];
/// Inside the scroller.
pub(super) const AT: (f32, f32) = (100.0, 100.0);

pub(super) struct Fixture {
    pub app: RinchApp,
    pub scroller: u64,
}

/// The fixture, `scroller_style` added to the scroller's and `block_style`
/// to each block's.
pub(super) fn mount(scroller_style: &str, block_style: &str) -> Fixture {
    let blocks: Vec<(u32, String)> = HEIGHTS
        .iter()
        .map(|&h| (h, block_style.to_string()))
        .collect();
    mount_blocks(scroller_style, blocks)
}

/// A scroller holding `blocks`, each `(height, style)` with
/// `scroll-snap-align: start`.
pub(super) fn mount_blocks(scroller_style: &str, blocks: Vec<(u32, String)>) -> Fixture {
    let scroller_style = format!(
        "position: absolute; left: 0px; top: 0px; width: 300px; height: 200px; \
         overflow-y: auto; {scroller_style}"
    );
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "position: relative; width: 800px; height: 600px");
        let scroller = scope.create_element("div");
        scroller.set_attribute("style", &scroller_style);
        scroller.set_attribute("id", "scroller");
        for (i, (h, style)) in blocks.iter().enumerate() {
            let b = scope.create_element("div");
            b.set_attribute("id", &format!("i{i}"));
            b.set_attribute(
                "style",
                &format!("height: {h}px; scroll-snap-align: start; {style}"),
            );
            scroller.append_child(&b);
        }
        root.append_child(&scroller);
        // Somewhere else for a `lock_scroll` to be taken from.
        let overlay = scope.create_element("div");
        overlay.set_attribute("id", "overlay");
        overlay.set_attribute(
            "style",
            "position: absolute; left: 400px; top: 0px; width: 50px; height: 50px",
        );
        root.append_child(&overlay);
        root
    });
    app.mount_component(VP.0 as f32, VP.1 as f32);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    let scroller = by_id(&app, "scroller");
    app.doc
        .as_ref()
        .unwrap()
        .borrow_mut()
        .set_animation_clock_ms(Some(T0));
    app.handle_event(PlatformEvent::AboutToWait, VP, 1.0);
    Fixture { app, scroller }
}

/// A snap container with `mandatory` strictness.
pub(super) fn mandatory() -> Fixture {
    mount("scroll-snap-type: y mandatory", "")
}

pub(super) fn by_id(app: &RinchApp, id: &str) -> u64 {
    let d = app.doc.as_ref().unwrap().borrow();
    d.tree
        .nodes
        .iter()
        .find(|(_, n)| n.attributes().get("id") == Some(id))
        .map(|(n, _)| n)
        .unwrap_or_else(|| panic!("#{id}"))
}

impl Fixture {
    pub fn top(&self) -> f64 {
        let d = self.app.doc.as_ref().unwrap().borrow();
        d.tree.get(self.scroller).unwrap().scroll_offset.1
    }

    /// A programmatic `scroll_top` write, then the frame's layout.
    pub fn set_top(&mut self, v: f64) {
        self.app
            .doc
            .as_ref()
            .unwrap()
            .borrow_mut()
            .set_scroll_top(rinch_core::dom::NodeId(self.scroller), v);
        self.app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    }

    /// What the desktop shell sends for a winit wheel `delta` at [`AT`].
    pub fn wheel(&mut self, delta: MouseScrollDelta) {
        let (x, y) = AT;
        self.app
            .handle_event(PlatformEvent::MouseMove { x, y }, VP, 1.0);
        let event = crate::shell::rinch_runtime::wheel_platform_event(delta, AT, 1.0)
            .expect("a line or pixel delta is an event");
        self.app.handle_event(event, VP, 1.0);
    }

    /// `lines` lines of a line wheel toward the end (winit's sign is the
    /// opposite).
    pub fn lines(&mut self, lines: f32) {
        self.wheel(MouseScrollDelta::LineDelta(0.0, -lines));
    }

    /// `px` of a pixel wheel toward the end.
    pub fn pixels(&mut self, px: f64) {
        self.wheel(MouseScrollDelta::PixelDelta(
            winit::dpi::PhysicalPosition::new(0.0, -px),
        ));
    }

    /// A finger or momentum gesture's event, as the shell sends it before
    /// its wheel.
    pub fn gesture(
        &mut self,
        source: rinch_platform::ScrollGestureSource,
        phase: rinch_platform::ScrollGesturePhase,
    ) {
        let (x, y) = AT;
        self.app.handle_event(
            PlatformEvent::ScrollGesture {
                x,
                y,
                source,
                phase,
            },
            VP,
            1.0,
        );
    }

    pub fn key(&mut self, key: KeyCode) {
        self.app.handle_event(
            PlatformEvent::KeyDown {
                key,
                logical_key: None,
                text: None,
                modifiers: Modifiers::default(),
                repeat: KeyRepeat::Fresh,
            },
            VP,
            1.0,
        );
    }

    /// A press and release inside the scroller: where a key scroll starts.
    pub fn click_inside(&mut self) {
        let (x, y) = AT;
        for event in [
            PlatformEvent::MouseMove { x, y },
            PlatformEvent::MouseDown {
                x,
                y,
                button: rinch_platform::MouseButton::Left,
            },
            PlatformEvent::MouseUp {
                x,
                y,
                button: rinch_platform::MouseButton::Left,
            },
        ] {
            self.app.handle_event(event, VP, 1.0);
        }
    }

    /// One loop turn `FRAME_MS` after the last, with the layout it owes.
    pub fn frame(&mut self) {
        self.app
            .doc
            .as_ref()
            .unwrap()
            .borrow_mut()
            .advance_animation_clock_ms(FRAME_MS);
        self.app.handle_event(PlatformEvent::AboutToWait, VP, 1.0);
        if self.app.has_pending_layout() {
            self.app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
        }
    }

    /// `n` frames.
    pub fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame();
        }
    }

    /// Frames until nothing glides or waits (at most 3 s): the offset then.
    pub fn settle(&mut self) -> f64 {
        for _ in 0..300 {
            if !self.app.wheel_scroll_animating() && self.app.snap_gestures.is_idle() {
                break;
            }
            self.frame();
        }
        assert!(
            self.app.snap_gestures.is_idle(),
            "the gesture never came to rest"
        );
        self.top()
    }
}
