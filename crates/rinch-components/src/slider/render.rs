//! `Slider`'s render: the tree, the pointer drag, the keys and the reactive
//! value (#2185).

use std::cell::Cell;
use std::rc::Rc;

use rinch_core::{
    Component, Drag, Signal, ValueCallback,
    dom::{NodeHandle, RenderScope},
    get_click_context,
};

use super::value::{SliderRange, format_value};
use super::{Slider, SliderMark};

/// Class on the root while a pointer drag runs, so the label stays up when
/// the pointer leaves the slider mid-drag (Mantine shows it while dragging).
const DRAGGING: &str = "rinch-slider--dragging";

/// Reports value changes to the app, at most once per distinct value.
#[derive(Clone)]
struct Emitter {
    value: Signal<f64>,
    /// `value_signal` was the app's: the slider shows it and never writes it.
    controlled: bool,
    /// The value last reported (or shown, at the start of a gesture), which a
    /// drag frame must differ from to report: a frame is not a change.
    last: Rc<Cell<f64>>,
    onchange: Option<ValueCallback<f64>>,
    onchange_end: Option<ValueCallback<f64>>,
}

impl Emitter {
    /// A gesture starts from the value on screen.
    fn begin(&self) {
        self.last.set(self.value.get());
    }

    /// `value` as the new value; `false` (and nothing reported) when it is
    /// the one last reported.
    fn change(&self, value: f64) -> bool {
        if value == self.last.get() {
            return false;
        }
        self.last.set(value);
        if !self.controlled {
            self.value.set(value);
        }
        if let Some(cb) = &self.onchange {
            cb.invoke(value);
        }
        true
    }

    /// The gesture committed at the value last reported.
    fn end(&self) {
        if let Some(cb) = &self.onchange_end {
            cb.invoke(self.last.get());
        }
    }
}

impl Component for Slider {
    fn render(&self, __scope: &mut RenderScope, children: &[NodeHandle]) -> NodeHandle {
        let range = self.range();
        let controlled = self.value_signal.is_some();
        let value = match self.value_signal {
            Some(signal) => signal,
            None => Signal::new(range.clamp(self.value.unwrap_or_else(|| range.clamp(0.0)))),
        };

        let container = rinch_macros::rsx! { div {} };
        container.set_attribute("class", &self.class_string());
        if !self.color.is_empty() {
            let c = &self.color;
            let color = if c.starts_with('#') || c.starts_with("rgb") || c.starts_with("hsl") {
                c.clone()
            } else {
                format!("var(--rinch-color-{c}-6)")
            };
            container.set_attribute("style", &format!("--rinch-slider-color: {color}"));
        }
        self.write_aria(&container, &range);

        // The bar and thumb move by transform (scaleX / translateX): paint
        // only, no Taffy relayout.
        let track = rinch_macros::rsx! { div { class: "rinch-slider__track" } };
        let bar = rinch_macros::rsx! { div { class: "rinch-slider__bar" } };
        track.append_child(&bar);

        // The wrapper is the track's width; translateX(X%) of it puts its left
        // edge at the value, and the zero-width anchor centres the thumb and
        // label there.
        let thumb_wrapper = rinch_macros::rsx! { div { class: "rinch-slider__thumb-wrapper" } };
        let thumb_anchor = rinch_macros::rsx! { div { class: "rinch-slider__thumb-anchor" } };
        let format = self.formatter();
        // The label's text follows the value (the effect below); it used to
        // be written once, at render, and never again.
        let label_text = self.has_label().then(|| {
            let label = rinch_macros::rsx! { div { class: "rinch-slider__label" } };
            let text = __scope.create_text("");
            label.append_child(&text);
            thumb_anchor.append_child(&label);
            text
        });
        let thumb = rinch_macros::rsx! { div { class: "rinch-slider__thumb" } };
        // Children are the thumb's content (Mantine's `thumbChildren`).
        for child in children {
            thumb.append_child(child);
        }
        thumb_anchor.append_child(&thumb);
        thumb_wrapper.append_child(&thumb_anchor);

        let overlay = rinch_macros::rsx! { div { class: "rinch-slider__overlay" } };
        container.append_child(&track);
        // Beside the track, not in it: the track clips, and mark labels hang
        // below it.
        let marks = self.render_marks(__scope, &container, &range);
        container.append_child(&thumb_wrapper);
        container.append_child(&overlay);

        let emitter = Emitter {
            value,
            controlled,
            last: Rc::new(Cell::new(value.get())),
            onchange: self.onchange.clone(),
            onchange_end: self.onchange_end.clone(),
        };
        if !self.disabled {
            wire_pointer(__scope, &container, &overlay, range, emitter.clone());
            wire_keys(__scope, &container, range, emitter);
        }

        let inverted = self.inverted;
        let announce_text = !self.label.is_empty() || self.label_fn.is_some();
        let root = container.clone();
        __scope.create_effect(move || {
            let current = value.get();
            let f = range.fraction(current);
            let fill = if inverted { 1.0 - f } else { f };
            bar.set_style("transform", &format!("scaleX({fill})"));
            thumb_wrapper.set_style("transform", &format!("translateX({}%)", f * 100.0));
            root.set_attribute("aria-valuenow", &format_value(current));
            if label_text.is_some() || announce_text {
                let text = format(current);
                if let Some(node) = &label_text {
                    node.set_text(&text);
                }
                if announce_text {
                    root.set_attribute("aria-valuetext", &text);
                }
            }
            for (node, at) in &marks {
                let filled = if inverted {
                    *at >= current
                } else {
                    *at <= current
                };
                if filled {
                    node.add_class("rinch-slider__mark--filled");
                } else {
                    node.remove_class("rinch-slider__mark--filled");
                }
            }
        });

        container
    }
}

impl Slider {
    /// The WAI-ARIA slider's static attributes, and the Tab stop.
    fn write_aria(&self, root: &NodeHandle, range: &SliderRange) {
        root.set_attribute("role", "slider");
        root.set_attribute("aria-valuemin", &format_value(range.min));
        root.set_attribute("aria-valuemax", &format_value(range.max));
        root.set_attribute("aria-orientation", "horizontal");
        if !self.thumb_label.is_empty() {
            root.set_attribute("aria-label", &self.thumb_label);
        }
        if self.disabled {
            root.set_attribute("aria-disabled", "true");
        } else {
            root.set_attribute("tabindex", "0");
        }
    }

    /// The marks, in a layer appended to `root`; each dot with the value it
    /// marks, for the fill effect.
    fn render_marks(
        &self,
        __scope: &mut RenderScope,
        root: &NodeHandle,
        range: &SliderRange,
    ) -> Vec<(NodeHandle, f64)> {
        if self.marks.is_empty() {
            return Vec::new();
        }
        let layer = rinch_macros::rsx! { div { class: "rinch-slider__marks" } };
        let mut out = Vec::with_capacity(self.marks.len());
        for SliderMark { value, label } in &self.marks {
            let wrapper = rinch_macros::rsx! { div { class: "rinch-slider__mark-wrapper" } };
            wrapper.set_style("left", &format!("{}%", range.fraction(*value) * 100.0));
            let dot = rinch_macros::rsx! { div { class: "rinch-slider__mark" } };
            wrapper.append_child(&dot);
            if !label.is_empty() {
                let text = label.clone();
                let label =
                    rinch_macros::rsx! { div { class: "rinch-slider__mark-label", {text} } };
                wrapper.append_child(&label);
            }
            layer.append_child(&wrapper);
            out.push((dot, *value));
        }
        root.append_child(&layer);
        out
    }
}

/// A press on the track moves the value there and starts a drag; each frame
/// reports only a new value, and the drag's end commits.
fn wire_pointer(
    __scope: &mut RenderScope,
    root: &NodeHandle,
    overlay: &NodeHandle,
    range: SliderRange,
    emitter: Emitter,
) {
    let root = root.clone();
    let handler_id = __scope.register_handler(move || {
        emitter.begin();
        emitter.change(range.at_fraction(get_click_context().percent_x() as f64));
        root.add_class(DRAGGING);

        let moving = emitter.clone();
        let (ended, cancelled) = (emitter.clone(), emitter.clone());
        let (end_root, cancel_root) = (root.clone(), root.clone());
        Drag::percent()
            .on_move(move |px, _py| {
                moving.change(range.at_fraction(px as f64));
            })
            .on_end(move |_, _| {
                end_root.remove_class(DRAGGING);
                ended.end();
            })
            // A drag the runtime ends without a release (a missed release it
            // heals, a pointer cancel) still leaves the value where the last
            // frame put it, and that value was reported: commit it, or an app
            // persisting on `onchange_end` keeps a value the screen no longer
            // shows.
            .on_cancel(move |_, _| {
                cancel_root.remove_class(DRAGGING);
                cancelled.end();
            })
            .start();
    });
    overlay.set_attribute("data-rid", &handler_id.to_string());
}

/// The WAI-ARIA slider keys on the focused slider. A key the slider binds is
/// consumed even at the end of the range (so an arrow does not scroll the
/// page), and reports only when it moved the value.
fn wire_keys(__scope: &mut RenderScope, root: &NodeHandle, range: SliderRange, emitter: Emitter) {
    let keys = __scope.register_key_handler(move |ev| {
        if ev.ctrl || ev.alt || ev.meta {
            return false;
        }
        emitter.begin();
        let Some(next) = range.keyed(emitter.last.get(), &ev.key) else {
            return false;
        };
        if emitter.change(next) {
            emitter.end();
        }
        true
    });
    root.set_attribute("data-onkeydown", &keys.0.to_string());
}
