//! The layout viewport is logical, not physical.

use super::*;

/// A window that reports a physical surface size and a scale factor.
struct FakeWindow {
    surface: (u32, u32),
    scale: f64,
}

impl PlatformWindow for FakeWindow {
    fn inner_size(&self) -> (u32, u32) {
        self.surface
    }
    fn scale_factor(&self) -> f64 {
        self.scale
    }
    fn request_redraw(&self) {}
    fn set_minimized(&self, _minimized: bool) {}
    fn set_maximized(&self, _maximized: bool) {}
    fn set_visible(&self, _visible: bool) {}
    fn is_maximized(&self) -> bool {
        false
    }
    fn drag_window(&self) -> Result<(), String> {
        Ok(())
    }
    fn set_title(&self, _title: &str) {}
}

/// The desktop shell used to hand the document `PlatformWindow::inner_size`
/// — the *physical* surface size — as its layout viewport, while paint
/// multiplies every layout coordinate by the same window's scale factor.
/// On a 1.25x display that laid the page out 1.25x too wide and then drew
/// it 1.25x larger again, so the rightmost fifth fell outside the surface:
/// a `flex: 1` child's trailing siblings (a row's confidence dots, the box
/// after a growing one) were laid out correctly and simply never appeared.
///
/// `run("probe", 460, 300, ..)` on a 1.25x display gets a 575x975 surface;
/// the viewport is 460 CSS pixels wide, not 575.
#[test]
fn layout_viewport_is_logical_not_physical() {
    let window = FakeWindow {
        surface: (575, 975),
        scale: 1.25,
    };
    assert_eq!(
        window.logical_size(),
        (460, 780),
        "layout must get the logical viewport, not the 575x975 surface size"
    );
}

/// The page must fit the surface once paint has scaled it — the invariant
/// the physical-size viewport broke.
#[test]
fn scaled_layout_viewport_fits_the_surface() {
    for &(surface, scale) in &[
        ((575u32, 975u32), 1.25f64),
        ((786, 1704), 2.0),
        ((491, 1065), 1.25),
    ] {
        let window = FakeWindow { surface, scale };
        let (vw, vh) = window.logical_size();
        let painted = (vw as f64 * scale, vh as f64 * scale);
        assert!(
            (painted.0 - surface.0 as f64).abs() <= 1.0
                && (painted.1 - surface.1 as f64).abs() <= 1.0,
            "viewport {vw}x{vh} painted at {scale}x is {painted:?}, \
             which does not fill the {surface:?} surface"
        );
    }
}

/// A 1x display is unaffected, and a nonsensical scale factor must not
/// collapse the viewport to zero.
#[test]
fn layout_viewport_degenerate_scales() {
    assert_eq!(
        FakeWindow {
            surface: (800, 600),
            scale: 1.0
        }
        .logical_size(),
        (800, 600)
    );
    assert_eq!(
        FakeWindow {
            surface: (800, 600),
            scale: 0.0
        }
        .logical_size(),
        (800, 600),
        "a zero scale factor must fall back to 1x, not divide by zero"
    );
    assert_eq!(
        FakeWindow {
            surface: (1, 1),
            scale: 4.0
        }
        .logical_size(),
        (1, 1),
        "the viewport must never round down to zero"
    );
    for bad in [f64::NAN, f64::INFINITY, -2.0] {
        assert_eq!(
            FakeWindow {
                surface: (800, 600),
                scale: bad
            }
            .logical_size(),
            (800, 600),
            "a {bad} scale factor must fall back to 1x"
        );
    }
}

/// The viewport the shell lays out at and the one `RinchApp::handle_event`
/// re-lays out at on every `ReRender` / `AboutToWait` must be the *same*
/// number. They are derived on opposite sides of the shell boundary — the
/// shell from the window, the app from the physical size it was handed — so
/// a divergence here silently reintroduces the oversized layout one frame
/// after mount.
#[test]
fn app_and_shell_agree_on_the_layout_viewport() {
    for &(surface, scale) in &[
        ((575u32, 975u32), 1.25f64),
        ((577, 977), 1.25),
        ((786, 1704), 2.0),
        ((800, 600), 1.0),
    ] {
        let window = FakeWindow { surface, scale };
        let (sw, sh) = window.logical_size();
        let (aw, ah) = RinchApp::layout_viewport(surface, scale);
        assert_eq!(
            (sw as f32, sh as f32),
            (aw, ah),
            "shell laid out {surface:?}@{scale}x at {sw}x{sh} but the app \
             re-lays it out at {aw}x{ah}"
        );
    }
}
