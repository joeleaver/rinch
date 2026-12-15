//! A drag moves the *painted* thumb as far as the pointer moved (#400).
//!
//! The oracle is the rasterised frame, not a second copy of the geometry:
//! the whole defect was two derivations of the same track agreeing with
//! neither the screen nor each other, so a test that asks
//! `scrollbar::scrollbars` where the thumb is would pass whatever those
//! two did. These press the bar, drag it, and measure where the grey
//! pixels went.

use super::*;

const SIZE: (u32, u32) = (800, 600);

/// A thumb pixel: 40% black composited over the container's white
/// background, so opaque mid-grey. The bare track is white and the page
/// outside is white too, so nothing else in the scanned column matches.
pub(super) fn is_thumb(p: [u8; 4]) -> bool {
    p[3] > 200 && p[0] > 100 && p[0] < 200 && p[1] == p[0] && p[2] == p[0]
}

/// The vertical centre of the painted thumb, in device pixels.
pub(super) fn thumb_centre(app: &mut RinchApp, container_w: f32) -> f64 {
    let (first, last) = thumb_span(app, container_w);
    // The centre rather than an edge, so the antialiased round caps cancel
    // instead of biasing the answer.
    (first + last) / 2.0
}

/// The first and last painted thumb rows in the column through the thumb's
/// middle, in device pixels.
pub(super) fn thumb_span(app: &mut RinchApp, container_w: f32) -> (f64, f64) {
    // What a real frame does: resolve, then paint. `build_pixels` skips
    // painting entirely unless `scene_dirty`, which `resolve_and_repaint`
    // is what sets — the shell reaches here via `AppAction::RequestRedraw`.
    app.resolve_and_repaint(SIZE.0 as f32, SIZE.1 as f32);
    app.has_previous_frame = false; // full repaint, no dirty-region cache
    let (pixels, w, h) = app.build_pixels(1.0, SIZE, false);
    // The thumb is `THICKNESS` wide, `MARGIN` in from the container's right
    // edge; the container sits at the document origin.
    let cx = (container_w as f64
        - rinch_dom::paint::scrollbar::MARGIN
        - rinch_dom::paint::scrollbar::THICKNESS / 2.0) as u32;
    assert!(cx < w, "scan column inside the surface");
    let (mut first, mut last) = (None::<u32>, None::<u32>);
    for y in 0..h {
        let i = ((y * w + cx) * 4) as usize;
        if is_thumb([pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]) {
            first.get_or_insert(y);
            last = Some(y);
        }
    }
    let (first, last) = (
        first.expect("a thumb is painted in the scanned column"),
        last.unwrap(),
    );
    (first as f64, last as f64)
}

/// Mount one scroll container at the document origin and return the app.
fn mount(container_style: &str, content_style: &str) -> RinchApp {
    let container_style = format!("position: absolute; left: 0; top: 0; {container_style}");
    let content_style = content_style.to_string();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute(
            "style",
            "position: relative; width: 800px; height: 600px; background: white",
        );
        let container = scope.create_element("div");
        container.set_attribute("style", &container_style);
        let content = scope.create_element("div");
        content.set_attribute("style", &content_style);
        container.append_child(&content);
        root.append_child(&container);
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    app
}

fn press(app: &mut RinchApp, x: f32, y: f32) {
    app.handle_event(
        PlatformEvent::MouseDown {
            x,
            y,
            button: rinch_platform::MouseButton::Left,
        },
        SIZE,
        1.0,
    );
}

fn drag_to(app: &mut RinchApp, x: f32, y: f32) {
    app.handle_event(PlatformEvent::MouseMove { x, y }, SIZE, 1.0);
}

/// The 20px minimum thumb. 100px of a 800px document leaves a thumb of 12,
/// which paint draws at 20 — so the thumb can travel 76px, not the 84 a
/// track-length ratio assumes. The input path never knew about the clamp,
/// so the thumb *lagged*: before this fix a 40px drag moved it 36.2px.
#[test]
fn dragging_a_min_clamped_thumb_moves_it_as_far_as_the_pointer() {
    let mut app = mount(
        "width: 200px; height: 100px; overflow-y: auto; background: white",
        "width: 40px; height: 800px; background: white",
    );

    // Press at the very top of the track: jump-to-click lands on 0.
    press(&mut app, 196.0, 2.0);
    let before = thumb_centre(&mut app, 200.0);

    drag_to(&mut app, 196.0, 42.0);
    let after = thumb_centre(&mut app, 200.0);

    let moved = after - before;
    assert!(
        (moved - 40.0).abs() <= 1.0,
        "a 40px drag must move the painted thumb 40px, moved {moved}"
    );
    // The pre-fix answer, stated so this test is known to bite.
    assert!(
        moved > 38.0,
        "36.2px was the pre-fix answer, and it must not pass"
    );
}

/// The other half: paint measures the track across the container's
/// **border box** and the input path used to measure it across the
/// **content box**, so any border or padding separated them. Here a 4px
/// border makes the two tracks 96 and 88 — before this fix a 30px drag
/// moved the thumb 32.7px, i.e. it ran *ahead* of the pointer.
#[test]
fn dragging_the_thumb_of_a_bordered_container_moves_it_as_far_as_the_pointer() {
    let mut app = mount(
        "box-sizing: border-box; width: 200px; height: 100px; border: 4px solid white; \
             overflow-y: auto; background: white",
        "width: 40px; height: 300px; background: white",
    );

    press(&mut app, 196.0, 2.0);
    let before = thumb_centre(&mut app, 200.0);

    drag_to(&mut app, 196.0, 32.0);
    let after = thumb_centre(&mut app, 200.0);

    let moved = after - before;
    assert!(
        (moved - 30.0).abs() <= 1.0,
        "a 30px drag must move the painted thumb 30px, moved {moved}"
    );
    assert!(
        moved < 32.0,
        "32.7px was the pre-fix answer, and it must not pass"
    );
}
