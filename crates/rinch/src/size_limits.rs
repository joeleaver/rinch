//! A window's minimum and maximum size (issue #3296): what
//! `WindowProps::min_size` / `max_size` ask, read once into [`SizeLimits`]
//! for every place that holds them — winit's attributes and setters, rinch's
//! own resize paths (a layer surface's resize gesture, `set_current_window_size`,
//! the size a hidden window comes back at) and `rinch::testing`'s `TestApp`.
//!
//! The props are in CSS pixels; winit's logical units are the display's,
//! which the app's zoom (`rinch::window::set_zoom`) makes larger:
//! [`SizeLimits::zoomed`] converts.

use rinch_core::element::WindowProps;

/// A window's size limits, `(width, height)` each, in one unit: CSS px from
/// [`SizeLimits::of`], the display's logical px after [`SizeLimits::zoomed`].
/// A maximum is never below the minimum on either axis (the minimum wins,
/// as in CSS).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct SizeLimits {
    pub min: Option<(f64, f64)>,
    pub max: Option<(f64, f64)>,
}

/// One of a window's two limits, as `set_current_window_min_size` /
/// `set_current_window_max_size` change them at run time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SizeLimit {
    Min,
    Max,
}

impl SizeLimit {
    /// Store `value` (CSS px; `None` for none) as this limit in `props`, so
    /// that what reads the props from here on (a window made again by a
    /// show, `rinch::testing`) has it.
    pub(crate) fn store(self, props: &mut WindowProps, value: Option<(f64, f64)>) {
        let value = value.map(|(width, height)| (width as f32, height as f32));
        match self {
            SizeLimit::Min => props.min_size = value,
            SizeLimit::Max => props.max_size = value,
        }
    }
}

/// A limit's value as given, when it is one: both axes finite and not
/// negative.
fn valid(limit: Option<(f32, f32)>) -> Option<(f64, f64)> {
    let (w, h) = limit?;
    let ok = |v: f32| v.is_finite() && v >= 0.0;
    (ok(w) && ok(h)).then_some((f64::from(w), f64::from(h)))
}

impl SizeLimits {
    /// The limits `props` asks for, in CSS px. A limit that is not one
    /// ([`Self::invalid_in`] names it) is left out; a window
    /// [sized by its content](WindowProps::size_to_content) has none.
    pub(crate) fn of(props: &WindowProps) -> Self {
        if props.size_to_content.is_some() {
            return Self::default();
        }
        Self::new(valid(props.min_size), valid(props.max_size))
    }

    /// The limits for `min` and `max`, the maximum raised to the minimum on
    /// an axis where it is below it.
    fn new(min: Option<(f64, f64)>, max: Option<(f64, f64)>) -> Self {
        let max = match (min, max) {
            (Some(min), Some(max)) => Some((max.0.max(min.0), max.1.max(min.1))),
            (_, max) => max,
        };
        SizeLimits { min, max }
    }

    /// The warning for a limit in `props` that [`Self::of`] leaves out, or
    /// one that a content-sized window ignores; `None` when there is none.
    pub(crate) fn invalid_in(props: &WindowProps) -> Option<String> {
        let given = props.min_size.is_some() || props.max_size.is_some();
        if given && props.size_to_content.is_some() {
            return Some(format!(
                "WindowProps::min_size / max_size on the window \"{}\" are ignored: it is \
                 sized by its content (size_to_content), whose ContentSizing has its own maximum",
                props.title
            ));
        }
        for (name, limit) in [("min_size", props.min_size), ("max_size", props.max_size)] {
            if limit.is_some() && valid(limit).is_none() {
                return Some(format!(
                    "WindowProps::{name} {limit:?} on the window \"{}\" is ignored: each value \
                     must be finite and not negative",
                    props.title
                ));
            }
        }
        None
    }

    /// These CSS-px limits in the display's logical px at `zoom`: each value
    /// times the zoom, a minimum rounded up and a maximum down to whole
    /// pixels (winit's Wayland backend keeps whole logical pixels, and the
    /// window must fit what rinch clamps to). A maximum rounded below its
    /// minimum is raised to it again.
    pub(crate) fn zoomed(self, zoom: f64) -> Self {
        let zoom = if zoom.is_finite() && zoom > 0.0 {
            zoom
        } else {
            1.0
        };
        let min = self
            .min
            .map(|(w, h)| ((w * zoom).ceil(), (h * zoom).ceil()));
        let max = self
            .max
            .map(|(w, h)| ((w * zoom).floor(), (h * zoom).floor()));
        Self::new(min, max)
    }

    /// Whether there is no limit at all.
    pub(crate) fn is_none(self) -> bool {
        self.min.is_none() && self.max.is_none()
    }

    /// `size` kept inside the limits, axis by axis (the same unit).
    pub(crate) fn clamp(self, size: (f64, f64)) -> (f64, f64) {
        let (mut w, mut h) = size;
        if let Some((max_w, max_h)) = self.max {
            w = w.min(max_w);
            h = h.min(max_h);
        }
        if let Some((min_w, min_h)) = self.min {
            w = w.max(min_w);
            h = h.max(min_h);
        }
        (w, h)
    }
}

/// The desktop shell's half: the limits into winit, in the display's logical
/// px ([`SizeLimits::zoomed`] first).
#[cfg(feature = "windowing")]
mod winit_glue {
    use super::SizeLimits;
    use winit::dpi::{LogicalSize, Size};
    use winit::window::{Window, WindowAttributes};

    fn logical(size: Option<(f64, f64)>) -> Option<Size> {
        size.map(|(w, h)| Size::Logical(LogicalSize::new(w, h)))
    }

    impl SizeLimits {
        /// `attrs` with its size kept inside these limits: a requested or
        /// saved size below the minimum (or above the maximum) is made at
        /// the nearest size they allow. Every size rinch gives a window it
        /// makes is logical; a physical one is left as it is.
        pub(crate) fn clamp_attributes_size(self, mut attrs: WindowAttributes) -> WindowAttributes {
            if let Some(Size::Logical(size)) = attrs.surface_size {
                attrs.surface_size = logical(Some(self.clamp((size.width, size.height))));
            }
            attrs
        }

        /// `attrs` with these limits for the window manager, and its size
        /// kept inside them ([`Self::clamp_attributes_size`]). Only for a
        /// resizable window: winit makes a window that is not one by giving
        /// it equal minimum and maximum sizes, which these would replace.
        pub(crate) fn apply_to_attributes(self, attrs: WindowAttributes) -> WindowAttributes {
            if self.is_none() {
                return attrs;
            }
            let mut attrs = self.clamp_attributes_size(attrs);
            attrs.min_surface_size = logical(self.min);
            attrs.max_surface_size = logical(self.max);
            attrs
        }

        /// Give a live, resizable window these limits (`None` clears one);
        /// see [`Self::apply_to_attributes`] for why only a resizable one.
        pub(crate) fn apply_to_window(self, window: &dyn Window) {
            window.set_min_surface_size(logical(self.min));
            window.set_max_surface_size(logical(self.max));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(min: Option<(f32, f32)>, max: Option<(f32, f32)>) -> WindowProps {
        WindowProps {
            min_size: min,
            max_size: max,
            ..Default::default()
        }
    }

    #[test]
    fn a_size_is_kept_inside_the_limits_axis_by_axis() {
        let limits = SizeLimits::of(&props(Some((300.0, 200.0)), Some((900.0, 700.0))));
        assert_eq!(limits.clamp((100.0, 450.0)), (300.0, 450.0));
        assert_eq!(limits.clamp((1200.0, 150.0)), (900.0, 200.0));
        assert_eq!(limits.clamp((500.0, 500.0)), (500.0, 500.0));
        // One limit alone.
        let min_only = SizeLimits::of(&props(Some((300.0, 200.0)), None));
        assert_eq!(min_only.clamp((5000.0, 10.0)), (5000.0, 200.0));
        let max_only = SizeLimits::of(&props(None, Some((900.0, 700.0))));
        assert_eq!(max_only.clamp((10.0, 5000.0)), (10.0, 700.0));
        assert!(SizeLimits::of(&props(None, None)).is_none());
    }

    /// CSS's rule: where they disagree, the minimum wins.
    #[test]
    fn the_minimum_wins_over_a_smaller_maximum() {
        let limits = SizeLimits::of(&props(Some((500.0, 100.0)), Some((400.0, 300.0))));
        assert_eq!(limits.max, Some((500.0, 300.0)));
        assert_eq!(limits.clamp((450.0, 50.0)), (500.0, 100.0));
    }

    /// The issue's numbers: a 1180 x 1060 minimum at zoom 0.9 is 1062 x 954
    /// of the display's logical px; off whole pixels the minimum rounds up
    /// and the maximum down, so the window fits both.
    #[test]
    fn the_limits_follow_the_zoom_in_whole_pixels() {
        let limits = SizeLimits::of(&props(Some((1180.0, 1060.0)), Some((1001.0, 2001.0))));
        let zoomed = limits.zoomed(0.9);
        assert_eq!(zoomed.min, Some((1062.0, 954.0)));
        // 1001 x 0.9 = 900.9 -> 900, raised to the minimum's 1062; 2001 x 0.9
        // = 1800.9 -> 1800.
        assert_eq!(zoomed.max, Some((1062.0, 1800.0)));
        let odd = SizeLimits::of(&props(Some((101.0, 99.0)), None)).zoomed(1.5);
        assert_eq!(odd.min, Some((152.0, 149.0)));
        assert_eq!(limits.zoomed(f64::NAN), limits, "a bad zoom is 1");
    }

    #[test]
    fn a_limit_that_is_no_size_is_ignored_and_named() {
        let bad = props(Some((f32::NAN, 10.0)), Some((800.0, 600.0)));
        assert_eq!(SizeLimits::of(&bad).min, None);
        assert_eq!(SizeLimits::of(&bad).max, Some((800.0, 600.0)));
        let warning = SizeLimits::invalid_in(&bad).expect("a warning");
        assert!(warning.contains("min_size"), "{warning}");
        let negative = props(None, Some((-1.0, 600.0)));
        assert!(SizeLimits::of(&negative).is_none());
        assert!(
            SizeLimits::invalid_in(&negative)
                .unwrap()
                .contains("max_size")
        );
        assert_eq!(SizeLimits::invalid_in(&props(Some((1.0, 1.0)), None)), None);
    }

    #[test]
    fn a_window_sized_by_its_content_has_no_limits() {
        let p = WindowProps {
            size_to_content: Some(Default::default()),
            ..props(Some((300.0, 200.0)), None)
        };
        assert!(SizeLimits::of(&p).is_none());
        assert!(
            SizeLimits::invalid_in(&p)
                .unwrap()
                .contains("size_to_content")
        );
    }

    #[cfg(feature = "windowing")]
    #[test]
    fn the_attributes_carry_the_limits_and_a_size_inside_them() {
        use winit::dpi::{LogicalSize, Size};
        use winit::window::WindowAttributes;
        let limits = SizeLimits::of(&props(Some((640.0, 480.0)), Some((1600.0, 1200.0))));
        let attrs = limits.apply_to_attributes(
            WindowAttributes::default().with_surface_size(LogicalSize::new(320.0, 2000.0)),
        );
        assert_eq!(
            attrs.min_surface_size,
            Some(Size::Logical(LogicalSize::new(640.0, 480.0)))
        );
        assert_eq!(
            attrs.max_surface_size,
            Some(Size::Logical(LogicalSize::new(1600.0, 1200.0)))
        );
        assert_eq!(
            attrs.surface_size,
            Some(Size::Logical(LogicalSize::new(640.0, 1200.0)))
        );
        // No limits: nothing set, the size as asked.
        let none = SizeLimits::default().apply_to_attributes(
            WindowAttributes::default().with_surface_size(LogicalSize::new(320.0, 2000.0)),
        );
        assert_eq!(none.min_surface_size, None);
        assert_eq!(
            none.surface_size,
            Some(Size::Logical(LogicalSize::new(320.0, 2000.0)))
        );
    }
}
