//! A pointer on a native `<input type=range>` focuses it, jumps its thumb and
//! drags it, as Chrome 159 does (#3730), through the real pointer path. Each
//! expected value is the one Chrome sets for the same press on the same box:
//! a 200x16 range at (50, 50), from 0 to 100.

use super::*;
use rinch_core::events::{InputCallback, register_input_handler};
use std::cell::{Cell, RefCell};

const VP: (u32, u32) = (800, 600);

struct Page {
    app: RinchApp,
    input: u64,
    heard: Rc<RefCell<Vec<String>>>,
}

/// A page with one `<input>` carrying `attrs`, 200x16 at (50, 50), with an
/// `oninput` and `onchange` that log `input:<v>` and `change:<v>`.
fn page(attrs: &'static [(&'static str, &'static str)]) -> Page {
    page_styled(
        "position: absolute; left: 50px; top: 50px; width: 200px; height: 16px; margin: 0",
        attrs,
    )
}

/// [`page`] with the input's `style` written as `style`.
fn page_styled(style: &'static str, attrs: &'static [(&'static str, &'static str)]) -> Page {
    let heard: Rc<RefCell<Vec<String>>> = Rc::default();
    let (hi, hc) = (heard.clone(), heard.clone());
    let oninput = register_input_handler(InputCallback::new(move |v: String| {
        hi.borrow_mut().push(format!("input:{v}"))
    }));
    let onchange = register_input_handler(InputCallback::new(move |v: String| {
        hc.borrow_mut().push(format!("change:{v}"))
    }));
    let id: Rc<Cell<u64>> = Rc::default();
    let id_in = id.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 800px; height: 600px");
        let input = scope.create_element("input");
        input.set_attribute("style", style);
        for (name, value) in attrs {
            input.set_attribute(name, value);
        }
        input.set_attribute("data-oninput", &oninput.0.to_string());
        input.set_attribute("data-onchange", &onchange.0.to_string());
        root.append_child(&input);
        id_in.set(input.node_id().0);
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    Page {
        app,
        input: id.get(),
        heard,
    }
}

impl Page {
    fn event(&mut self, event: PlatformEvent) {
        self.app.handle_event(event, VP, 1.0);
        self.app.resolve_and_repaint(800.0, 600.0);
    }

    fn down(&mut self, x: f32, y: f32) {
        self.down_with(x, y, MouseButton::Left);
    }

    fn down_with(&mut self, x: f32, y: f32, button: MouseButton) {
        self.event(PlatformEvent::MouseDown { x, y, button });
    }

    fn up(&mut self, x: f32, y: f32) {
        self.up_with(x, y, MouseButton::Left);
    }

    fn up_with(&mut self, x: f32, y: f32, button: MouseButton) {
        self.event(PlatformEvent::MouseUp { x, y, button });
    }

    fn to(&mut self, x: f32, y: f32) {
        self.event(PlatformEvent::MouseMove { x, y });
    }

    fn value(&self) -> Option<String> {
        let doc = self.app.doc.as_ref().unwrap();
        let d = doc.borrow();
        d.tree
            .get(self.input)
            .and_then(|n| n.attributes().get("value").map(str::to_owned))
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.heard.borrow_mut())
    }

    fn focused(&self) -> bool {
        self.app.focus_target == FocusTarget::Node(self.input)
    }
}

#[test]
fn a_press_focuses_a_range_and_moves_its_thumb_to_the_pointer() {
    // Before #3730 a press did neither: the range was no text field, and
    // the press-focus walk still took every `<input>` for the text engine's.
    let mut p = page(&[("type", "range"), ("value", "0")]);
    p.down(150.0, 58.0);
    assert!(p.focused(), "the press focused the range");
    assert_eq!(p.value().as_deref(), Some("50"));
    assert_eq!(p.take(), ["input:50"], "`change` waits for the release");
    p.up(150.0, 58.0);
    assert_eq!(p.take(), ["change:50"]);
    assert!(!p.app.pointer_captured());
}

#[test]
fn a_drag_holds_the_pointer_wherever_it_goes() {
    let mut p = page(&[("type", "range"), ("value", "0")]);
    p.down(150.0, 58.0);
    assert!(p.app.pointer_captured(), "the range holds the pointer");
    // Chrome: 170 → 61; below the input, 190 → 72; past the window's right
    // edge → 100; past its left → 0; back on the track at 100 → 23.
    for (x, y, v) in [
        (170.0, 58.0, "61"),
        (190.0, 300.0, "72"),
        (900.0, 300.0, "100"),
        (-20.0, 300.0, "0"),
        (100.0, 58.0, "23"),
    ] {
        p.to(x, y);
        assert_eq!(p.value().as_deref(), Some(v), "at ({x}, {y})");
    }
    assert_eq!(
        p.take(),
        [
            "input:50",
            "input:61",
            "input:72",
            "input:100",
            "input:0",
            "input:23"
        ]
    );
    p.up(400.0, 500.0);
    assert_eq!(p.take(), ["change:23"], "one `change`, at the release");
    // The drag is over: a move sets nothing.
    p.to(200.0, 58.0);
    assert_eq!(p.value().as_deref(), Some("23"));
    assert!(p.take().is_empty());
}

#[test]
fn a_press_on_the_thumb_grabs_it_where_it_is() {
    // At 50 the thumb covers x 142..158 (Chrome: a press at 155 or 142
    // moves nothing, one at 158 sets 54).
    let mut p = page(&[("type", "range"), ("value", "50")]);
    p.down(155.0, 58.0);
    assert_eq!(p.value().as_deref(), Some("50"));
    assert!(p.take().is_empty());
    // The thumb's centre then follows the pointer: 156 sets 53.
    p.to(156.0, 58.0);
    assert_eq!(p.value().as_deref(), Some("53"));
    p.up(156.0, 58.0);
    assert_eq!(p.take(), ["input:53", "change:53"]);
    // A press and release on the thumb fire nothing.
    p.down(150.0, 58.0);
    p.up(150.0, 58.0);
    assert!(p.take().is_empty());
    // Beside the thumb, the press jumps: Chrome sets 54 at 158 and 45 at
    // 141 from 50.
    for (x, v) in [(158.0, "54"), (141.0, "45")] {
        let mut p = page(&[("type", "range"), ("value", "50")]);
        p.down(x, 58.0);
        assert_eq!(p.value().as_deref(), Some(v), "at {x}");
        p.up(x, 58.0);
    }
}

#[test]
fn a_drag_back_to_its_start_fires_no_change() {
    let mut p = page(&[("type", "range"), ("value", "50")]);
    p.down(150.0, 58.0);
    p.to(180.0, 58.0);
    p.to(150.0, 58.0);
    p.up(150.0, 58.0);
    assert_eq!(p.take(), ["input:66", "input:50"]);
}

#[test]
fn a_disabled_range_takes_no_press() {
    let mut p = page(&[("type", "range"), ("value", "0"), ("disabled", "")]);
    p.down(150.0, 58.0);
    assert!(!p.focused());
    assert!(!p.app.pointer_captured());
    p.to(200.0, 58.0);
    p.up(200.0, 58.0);
    assert_eq!(p.value().as_deref(), Some("0"));
    assert!(p.take().is_empty());
}

#[test]
fn another_button_focuses_a_range_without_moving_it() {
    let mut p = page(&[("type", "range"), ("value", "0")]);
    p.down_with(150.0, 58.0, MouseButton::Middle);
    assert!(p.focused());
    assert!(!p.app.pointer_captured());
    p.up_with(150.0, 58.0, MouseButton::Middle);
    assert_eq!(p.value().as_deref(), Some("0"));
    assert!(p.take().is_empty());
}

#[test]
fn a_right_to_left_range_runs_from_the_right() {
    // Chrome: 50px in from the left of a `dir=rtl` range sets 77.
    let mut p = page(&[("type", "range"), ("value", "0"), ("dir", "rtl")]);
    p.down(100.0, 58.0);
    p.up(100.0, 58.0);
    assert_eq!(p.take(), ["input:77", "change:77"]);
}

#[test]
fn a_press_focuses_the_other_inputs_that_take_no_text() {
    // Chrome focuses a checkbox, a radio, a color and a submit input on the
    // press; rinch's press-focus walk gave every `<input>` to the text
    // engine, which takes none of them.
    for ty in ["checkbox", "radio", "color", "submit"] {
        let mut p = page(match ty {
            "checkbox" => &[("type", "checkbox")],
            "radio" => &[("type", "radio")],
            "color" => &[("type", "color")],
            _ => &[("type", "submit")],
        });
        p.down(60.0, 58.0);
        p.up(60.0, 58.0);
        assert!(p.focused(), "{ty}");
        assert!(p.app.focused_input_state.is_none(), "{ty} is no text field");
    }
}

#[test]
fn a_key_during_a_drag_commits_its_own_change() {
    // Chrome, press 100px in, ArrowRight with the button held, release:
    // `input:23`, `input:24`, `change:24`, one `change` in all.
    let mut p = page(&[("type", "range"), ("value", "50")]);
    p.down(100.0, 58.0);
    p.event(PlatformEvent::KeyDown {
        key: KeyCode::ArrowRight,
        logical_key: None,
        text: None,
        modifiers: Modifiers::default(),
        repeat: KeyRepeat::Fresh,
    });
    p.event(PlatformEvent::KeyUp {
        key: KeyCode::ArrowRight,
        logical_key: None,
        modifiers: Modifiers::default(),
    });
    p.up(100.0, 58.0);
    assert_eq!(p.take(), ["input:23", "input:24", "change:24"]);
}

/// An unsized range can be pressed (#3738): it was 0x0, so no press reached
/// it. Chrome 159, a bare range at (50, 50) from 0 to 100: its 2px margin
/// puts the 129x16 box at (52, 52), and a press at x 100 sets 35, at 150 sets
/// 80, at 175 sets 100.
#[test]
fn an_unsized_range_takes_a_press_on_its_default_track() {
    for (x, v) in [(100.0, "35"), (150.0, "80"), (175.0, "100")] {
        let mut p = page_styled(
            "position: absolute; left: 50px; top: 50px",
            &[("type", "range"), ("value", "0")],
        );
        p.down(x, 60.0);
        assert!(p.focused(), "the press at {x} reached the range");
        assert_eq!(p.value().as_deref(), Some(v), "Chrome 159 at x {x}");
        p.up(x, 60.0);
        assert_eq!(p.take(), [format!("input:{v}"), format!("change:{v}")]);
    }
}

#[cfg(software_shell)]
impl Page {
    /// The software renderer's next frame, and its counters.
    fn frame(&mut self) -> (Vec<u8>, rinch_dom::perf::FrameStats) {
        self.app.resolve_and_repaint(800.0, 600.0);
        let px = self.app.build_pixels(1.0, VP, false).0.to_vec();
        (px, self.app.end_perf_frame().expect("mounted"))
    }

    /// Write the `value` attribute, as an app does.
    fn set_value(&mut self, value: &str) {
        let id = rinch_core::dom::NodeId(self.input);
        let doc = self.app.doc.clone().expect("mounted");
        doc.borrow_mut().set_attribute(id, "value", value);
    }
}

#[cfg(software_shell)]
fn rgb_at(px: &[u8], x: u32, y: u32) -> [u8; 3] {
    let i = ((y * VP.0 + x) * 4) as usize;
    [px[i], px[i + 1], px[i + 2]]
}

/// A range draws its thumb and track (#3774), and a new value repaints it
/// alone.
#[cfg(software_shell)]
#[test]
fn a_range_is_painted_and_a_new_value_damages_it_alone() {
    use rinch_dom::perf::Counter;
    let mut p = page(&[("type", "range"), ("value", "25")]);
    let (px, _) = p.frame();
    // The thumb's centre is at x = 50 + 8 + 0.25 * 184 = 104.
    assert_eq!(rgb_at(&px, 104, 52), [0x00, 0x75, 0xff], "thumb");
    assert_eq!(rgb_at(&px, 75, 58), [0x00, 0x75, 0xff], "filled track");
    assert_eq!(rgb_at(&px, 200, 58), [0xef, 0xef, 0xef], "track");

    p.set_value("75");
    let (px, stats) = p.frame();
    assert_eq!(rgb_at(&px, 196, 52), [0x00, 0x75, 0xff], "thumb moved");
    assert_eq!(rgb_at(&px, 104, 52), [0xff, 0xff, 0xff], "and left");
    assert_eq!(stats.get(Counter::RepaintFull), 0, "{stats:?}");
    // The 200x16 box, its thumb's reach and the damage padding.
    assert!(stats.get(Counter::RepaintedPx) <= 220 * 40, "{stats:?}");

    // A thumb that padding puts past the box's bottom (at 84) leaves nothing
    // behind there: its centre is at y = 50 + 30 + 2.
    let mut p = page_styled(
        "position: absolute; left: 50px; top: 50px; width: 200px; height: 4px; margin: 0; \
         padding-top: 30px",
        &[("type", "range"), ("value", "25")],
    );
    let (px, _) = p.frame();
    assert_eq!(rgb_at(&px, 104, 88), [0x00, 0x75, 0xff], "thumb");
    p.set_value("75");
    let (px, stats) = p.frame();
    assert_eq!(rgb_at(&px, 196, 88), [0x00, 0x75, 0xff], "thumb moved");
    assert_eq!(rgb_at(&px, 104, 88), [0xff, 0xff, 0xff], "and left");
    assert_eq!(stats.get(Counter::RepaintFull), 0, "{stats:?}");
}

/// A range of no width or height still draws its thumb, past its box, as
/// Chrome 159 does (#3990): a press on it there reaches the range, and a new
/// value leaves nothing of it behind.
#[cfg(software_shell)]
#[test]
fn a_range_of_no_area_draws_and_takes_its_thumb() {
    use rinch_dom::perf::Counter;
    // Within the rounding of the opacity group one case is drawn through.
    let blue = |[r, g, b]: [u8; 3]| r < 8 && g.abs_diff(0x75) < 4 && b == 0xff;
    // Each case: the style, the thumb's centre at 0 and at 100, and a point
    // on the thumb at 0 that is outside the box.
    for (style, low, high, past) in [
        (
            "position: absolute; left: 50px; top: 50px; width: 0; height: 0; margin: 0",
            (58, 50),
            (42, 50),
            (61.0, 47.0),
        ),
        (
            "position: absolute; left: 50px; top: 50px; width: 0; height: 16px; margin: 0; \
             opacity: 0.99",
            (58, 58),
            (42, 58),
            (61.0, 58.0),
        ),
        // In flow, above everything its parent covers.
        (
            "display: block; width: 200px; height: 0; margin: 50px 0 0 50px",
            (58, 50),
            (242, 50),
            (58.0, 45.0),
        ),
    ] {
        let mut p = page_styled(style, &[("type", "range"), ("value", "0")]);
        let (px, _) = p.frame();
        assert!(blue(rgb_at(&px, low.0, low.1)), "{style}");
        p.set_value("100");
        let (px, stats) = p.frame();
        assert!(blue(rgb_at(&px, high.0, high.1)), "moved: {style}");
        assert_eq!(rgb_at(&px, low.0 - 3, low.1), [0xff; 3], "left: {style}");
        assert_eq!(stats.get(Counter::RepaintFull), 0, "{style} {stats:?}");
        p.set_value("0");
        p.frame();
        p.down(past.0, past.1);
        assert!(p.focused(), "the press reached the thumb: {style}");
        assert_eq!(p.value().as_deref(), Some("0"), "and grabbed it: {style}");
    }
}

/// `overflow: hidden` on a range clips its thumb, painted and pressed, as in
/// Chrome 159 (#3990).
#[cfg(software_shell)]
#[test]
fn a_clipping_range_clips_its_thumb() {
    let style = "position: absolute; left: 50px; top: 50px; width: 200px; height: 4px; margin: 0; \
                 overflow: hidden";
    let mut p = page_styled(style, &[("type", "range"), ("value", "50")]);
    let (px, _) = p.frame();
    assert_eq!(rgb_at(&px, 150, 52), [0x00, 0x75, 0xff], "inside");
    assert_eq!(rgb_at(&px, 150, 47), [0xff; 3], "above");
    assert_eq!(rgb_at(&px, 150, 57), [0xff; 3], "below");
    p.down(150.0, 47.0);
    assert!(!p.focused(), "nothing is there to press");
}

/// An outer `box-shadow` shows 1px into a native range's border box, as in
/// Chrome 159 (#3990), and not into an `appearance: none` one.
#[cfg(software_shell)]
#[test]
fn a_shadow_under_a_range_shows_a_pixel_inside_it() {
    const RED: [u8; 3] = [0xff, 0, 0];
    for (appearance, ring) in [("auto", RED), ("none", [0xff; 3])] {
        let style: &'static str = Box::leak(
            format!(
                "position: absolute; left: 50px; top: 50px; width: 200px; height: 20px; \
                 margin: 0; box-shadow: 0 0 0 5px red; appearance: {appearance}"
            )
            .into_boxed_str(),
        );
        let mut p = page_styled(style, &[("type", "range")]);
        let (px, _) = p.frame();
        assert_eq!(rgb_at(&px, 100, 49), RED, "outside, {appearance}");
        assert_eq!(rgb_at(&px, 100, 50), ring, "the first row, {appearance}");
        assert_eq!(rgb_at(&px, 100, 51), [0xff; 3], "the next, {appearance}");
    }
}

/// `accent-color` takes `light-dark()` by the range's own colour scheme, and
/// `currentcolor` on a range no author colours is Chrome's grey, not the
/// parent's text colour (#3990; Chrome 159's values).
#[cfg(software_shell)]
#[test]
fn an_accent_of_light_dark_and_of_currentcolor() {
    for (style, thumb) in [
        ("accent-color: light-dark(#ff0000, #00ff00)", [0xff, 0, 0]),
        (
            "color-scheme: dark; accent-color: light-dark(#ff0000, #00ff00)",
            [0, 0xff, 0],
        ),
        ("accent-color: currentcolor", [0x9d, 0x96, 0x8e]),
        (
            "color: #336699; accent-color: currentcolor",
            [0x33, 0x66, 0x99],
        ),
    ] {
        let style: &'static str = Box::leak(
            format!(
                "position: absolute; left: 50px; top: 50px; width: 200px; height: 16px; \
                 margin: 0; {style}"
            )
            .into_boxed_str(),
        );
        let mut p = page_styled(style, &[("type", "range")]);
        let (px, _) = p.frame();
        assert_eq!(rgb_at(&px, 150, 58), thumb, "{style}");
    }
}
