//! Slider component.
//!
//! A range input with fine-grained reactive updates, modelled on Mantine's
//! Slider and the WAI-ARIA slider pattern (#2185): `onchange` on each value
//! change, `onchange_end` when a drag or a key step commits, the arrow, Page
//! and Home / End keys, `role="slider"` with its `aria-value*`, and a value
//! label that follows the value.

mod render;
mod value;

use std::rc::Rc;

use rinch_core::{Signal, ValueCallback};

pub use value::SliderRange;
/// Slider size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SliderSize {
    Xs,
    Sm,
    #[default]
    Md,
    Lg,
    Xl,
}

impl SliderSize {
    pub fn class_name(&self) -> &'static str {
        match self {
            SliderSize::Xs => "rinch-slider--xs",
            SliderSize::Sm => "rinch-slider--sm",
            SliderSize::Md => "rinch-slider--md",
            SliderSize::Lg => "rinch-slider--lg",
            SliderSize::Xl => "rinch-slider--xl",
        }
    }
}

impl std::str::FromStr for SliderSize {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "xs" => Ok(SliderSize::Xs),
            "sm" => Ok(SliderSize::Sm),
            "md" => Ok(SliderSize::Md),
            "lg" => Ok(SliderSize::Lg),
            "xl" => Ok(SliderSize::Xl),
            _ => Err(()),
        }
    }
}

/// One mark on a [`Slider`]'s track (Mantine's `marks`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SliderMark {
    /// Where the mark sits, in the slider's units.
    pub value: f64,
    /// Text under the mark; empty for a bare dot.
    pub label: String,
}

impl SliderMark {
    /// A mark at `value` with `label` under it.
    pub fn new(value: f64, label: impl Into<String>) -> Self {
        Self {
            value,
            label: label.into(),
        }
    }
}

/// A range slider input with fine-grained reactive updates.
///
/// It is a single Tab stop (`role="slider"`, `aria-valuenow` /
/// `aria-valuemin` / `aria-valuemax`). A press on the track moves the thumb
/// there and starts a drag; the arrow keys move it a `step`, Page Up / Page
/// Down a `large_step`, Home / End to the ends.
///
/// - `onchange` fires each time the value changes: on the press, then on each
///   drag frame **whose snapped value differs** from the last one reported,
///   and on each key step. It does not fire for a frame that lands on the same
///   step.
/// - `onchange_end` fires once when the drag ends (the release, or a drag the
///   runtime ends without one: a missed release it heals, a pointer cancel),
///   with the final value, and after each key step that moved the value. Put
///   expensive work (persistence, undo entries) here.
///
/// Without `value_signal` the slider keeps its own value, starting at `value`
/// (Mantine's `defaultValue`), and moves with no callbacks attached. With one
/// it is controlled: it shows the signal and leaves writing it to `onchange`.
///
/// # Example (controlled)
///
/// ```ignore
/// let volume = Signal::new(50.0);
///
/// rsx! {
///     Slider {
///         value_signal: Some(volume),
///         onchange: move |v| volume.set(v),
///         onchange_end: move |v| save_volume(v),
///         label: "{value}%",
///     }
/// }
/// ```
///
/// # Example (uncontrolled)
///
/// ```ignore
/// rsx! {
///     Slider {
///         value: 20.0,
///         step: 5.0,
///         onchange_end: move |v| save_volume(v),
///     }
/// }
/// ```
pub struct Slider {
    /// Minimum value (default `0`).
    pub min: Option<f64>,
    /// Maximum value (default `100`).
    pub max: Option<f64>,
    /// The starting value of an uncontrolled slider (Mantine's
    /// `defaultValue`), clamped to the range; default `0` clamped to the
    /// range. Ignored when `value_signal` is set.
    pub value: Option<f64>,
    /// The value, for a controlled slider: the bar, thumb, label and
    /// `aria-valuenow` follow it, and `onchange` is expected to write it.
    pub value_signal: Option<Signal<f64>>,
    /// The step values snap to, counted from `min` (default `1`, as Chrome
    /// and Mantine). `0.0` makes the slider continuous.
    pub step: Option<f64>,
    /// What Page Up / Page Down move by (default a tenth of the range, at
    /// least one step).
    pub large_step: Option<f64>,
    /// Size (xs, sm, md, lg, xl).
    pub size: String,
    /// Color.
    pub color: String,
    /// Border radius.
    pub radius: String,
    /// Whether the slider is disabled: no pointer, no keys, no Tab stop,
    /// `aria-disabled="true"`.
    pub disabled: bool,
    /// The label's text, with `{value}` replaced by the value
    /// (e.g. `"{value}%"`); empty shows the value alone. Also the
    /// `aria-valuetext`.
    pub label: String,
    /// Formats the label from the value; wins over `label` (Mantine's
    /// `label` function). Also the `aria-valuetext`.
    pub label_fn: Option<Rc<dyn Fn(f64) -> String>>,
    /// Show the label while the pointer is over the slider, it is dragged,
    /// or it has keyboard focus (default `true`, as Mantine). With this and
    /// `label_always_on` both off there is no label.
    pub show_label_on_hover: bool,
    /// Show the label all the time.
    pub label_always_on: bool,
    /// Marks drawn on the track; each one at or below the value is filled.
    pub marks: Vec<SliderMark>,
    /// Fill the bar from the thumb to the end instead of from the start.
    pub inverted: bool,
    /// The slider's accessible name (`aria-label`; Mantine's `thumbLabel`).
    pub thumb_label: String,
    /// Fires each time the value changes (drag frames that land on a new
    /// step, the press, each key step).
    pub onchange: Option<ValueCallback<f64>>,
    /// Fires when a drag ends and after each key step that moved the value.
    pub onchange_end: Option<ValueCallback<f64>>,
}

impl Default for Slider {
    fn default() -> Self {
        Self {
            min: None,
            max: None,
            value: None,
            value_signal: None,
            step: None,
            large_step: None,
            size: String::new(),
            color: String::new(),
            radius: String::new(),
            disabled: false,
            label: String::new(),
            label_fn: None,
            show_label_on_hover: true,
            label_always_on: false,
            marks: Vec::new(),
            inverted: false,
            thumb_label: String::new(),
            onchange: None,
            onchange_end: None,
        }
    }
}

impl std::fmt::Debug for Slider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Slider")
            .field("min", &self.min)
            .field("max", &self.max)
            .field("value", &self.value)
            .field(
                "value_signal",
                &self.value_signal.as_ref().map(|_| "Signal<f64>"),
            )
            .field("step", &self.step)
            .field("disabled", &self.disabled)
            .field("label", &self.label)
            .field("marks", &self.marks)
            .finish_non_exhaustive()
    }
}

impl Slider {
    /// The range its `min`, `max`, `step` and `large_step` resolve to.
    pub fn range(&self) -> SliderRange {
        SliderRange::new(
            self.min.unwrap_or(0.0),
            self.max.unwrap_or(100.0),
            self.step,
            self.large_step,
        )
    }

    /// The text a value is shown and announced as: `label_fn`, else the
    /// `label` template, else the value itself.
    pub fn formatter(&self) -> Rc<dyn Fn(f64) -> String> {
        if let Some(f) = &self.label_fn {
            f.clone()
        } else if self.label.is_empty() {
            Rc::new(value::format_value)
        } else {
            let template = self.label.clone();
            Rc::new(move |v| template.replace("{value}", &value::format_value(v)))
        }
    }

    /// Whether the slider draws a label at all.
    pub fn has_label(&self) -> bool {
        self.show_label_on_hover || self.label_always_on
    }

    pub fn class_string(&self) -> String {
        let mut classes = vec!["rinch-slider"];

        let size: SliderSize = if self.size.is_empty() {
            SliderSize::default()
        } else {
            self.size.parse().unwrap_or_default()
        };
        classes.push(size.class_name());

        if !self.radius.is_empty() {
            let r = &self.radius;
            classes.push(match r.as_str() {
                "xs" => "rinch-slider--radius-xs",
                "sm" => "rinch-slider--radius-sm",
                "md" => "rinch-slider--radius-md",
                "lg" => "rinch-slider--radius-lg",
                "xl" => "rinch-slider--radius-xl",
                _ => "",
            });
        }

        if self.disabled {
            classes.push("rinch-slider--disabled");
        }

        if self.label_always_on {
            classes.push("rinch-slider--label-always-on");
        }

        // The hover rule is gated on this class (#2185): the label used to
        // show on hover whenever it existed, whatever the prop said.
        if self.show_label_on_hover {
            classes.push("rinch-slider--label-on-hover");
        }

        if self.inverted {
            classes.push("rinch-slider--inverted");
        }

        if self.marks.iter().any(|m| !m.label.is_empty()) {
            classes.push("rinch-slider--with-mark-labels");
        }

        classes.join(" ")
    }
}
