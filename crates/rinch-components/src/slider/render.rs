//! `Slider`'s render: the tree, the pointer drag, the keys and the reactive
//! value (#2185).

use std::cell::Cell;
use std::rc::Rc;

use rinch_core::{
    Component, Drag, Signal, ValueCallback,
    dom::{NodeHandle, RenderScope},
    get_click_context, untracked,
};

use super::value::{SliderRange, format_value};
use super::{Slider, SliderMark};

/// Class on the root while a pointer drag runs, so the label stays up when
/// the pointer leaves the slider mid-drag (Mantine shows it while dragging).
const DRAGGING: &str = "rinch-slider--dragging";

/// Class on the root of a right-to-left slider (#3666): its bar grows from
/// the right (`styles/slider.rs`).
const RTL: &str = "rinch-slider--rtl";

/// The slider's computed direction (#3666). A right-to-left slider runs from
/// `max` on the left to `min` on the right, as Chrome draws a range input
/// under `direction: rtl`: the thumb, the bar, the marks, a press on the track
/// and the horizontal arrows all read the track that way.
///
/// The direction is the root's computed `direction`, read where it is known:
/// at each key and press (so an input always acts in the direction the slider
/// has then), and each time the thumb's anchor moves on screen, which is how a
/// change of direction shows up between inputs (the anchor sits at the
/// track's inline start, so a flip moves it from one end to the other). The
/// first frame, before the first style pass, is drawn left to right.
#[derive(Clone, Copy)]
struct Direction {
    /// The direction the slider is drawn in.
    rtl: Signal<bool>,
}

impl Direction {
    /// The direction now, from `root`'s computed style if it is known (and
    /// kept for the drawing), else the last one known.
    fn read(&self, root: &NodeHandle) -> bool {
        match root.computed_rtl() {
            Some(rtl) => {
                self.rtl.set_if_changed(rtl);
                rtl
            }
            None => untracked(|| self.rtl.get()),
        }
    }

    /// A pointer's fraction of the track's width, from its left edge, as the
    /// fraction of the range from `min`.
    fn along(&self, root: &NodeHandle, px: f64) -> f64 {
        if self.read(root) { 1.0 - px } else { px }
    }
}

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
        let marks = self.render_marks(__scope, &container);
        container.append_child(&thumb_wrapper);
        container.append_child(&overlay);

        let emitter = Emitter {
            value,
            controlled,
            last: Rc::new(Cell::new(value.get())),
            onchange: self.onchange.clone(),
            onchange_end: self.onchange_end.clone(),
        };
        let direction = Direction {
            rtl: Signal::new(false),
        };
        {
            let (root, anchor_bounds) = (container.clone(), thumb_anchor.bounds_signal());
            __scope.create_effect(move || {
                anchor_bounds.get();
                direction.read(&root);
            });
        }
        if !self.disabled {
            wire_pointer(
                __scope,
                &container,
                &overlay,
                range,
                emitter.clone(),
                direction,
            );
            wire_keys(__scope, &container, range, emitter, direction);
        }

        let inverted = self.inverted;
        let announce_text = !self.label.is_empty() || self.label_fn.is_some();
        let root = container.clone();
        let drawn_rtl: Cell<Option<bool>> = Cell::new(None);
        __scope.create_effect(move || {
            let current = value.get();
            let rtl = direction.rtl.get();
            if drawn_rtl.replace(Some(rtl)) != Some(rtl) {
                if rtl {
                    root.add_class(RTL);
                } else {
                    root.remove_class(RTL);
                }
                for (wrapper, _, at) in &marks {
                    let from_left = range.fraction(*at);
                    let from_left = if rtl { 1.0 - from_left } else { from_left };
                    wrapper.set_style("left", &format!("{}%", from_left * 100.0));
                }
            }
            let f = range.fraction(current);
            let fill = if inverted { 1.0 - f } else { f };
            bar.set_style("transform", &format!("scaleX({fill})"));
            // The anchor sits at the wrapper's inline start: the left edge,
            // or the right one in a right-to-left slider.
            let shift = if rtl { -f } else { f };
            thumb_wrapper.set_style("transform", &format!("translateX({}%)", shift * 100.0));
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
            for (_, node, at) in &marks {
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

    /// The marks, in a layer appended to `root`; each wrapper and dot with
    /// the value it marks, for the render effect to place (by direction) and
    /// fill.
    fn render_marks(
        &self,
        __scope: &mut RenderScope,
        root: &NodeHandle,
    ) -> Vec<(NodeHandle, NodeHandle, f64)> {
        if self.marks.is_empty() {
            return Vec::new();
        }
        let layer = rinch_macros::rsx! { div { class: "rinch-slider__marks" } };
        let mut out = Vec::with_capacity(self.marks.len());
        for SliderMark { value, label } in &self.marks {
            let wrapper = rinch_macros::rsx! { div { class: "rinch-slider__mark-wrapper" } };
            let dot = rinch_macros::rsx! { div { class: "rinch-slider__mark" } };
            wrapper.append_child(&dot);
            if !label.is_empty() {
                let text = label.clone();
                let label =
                    rinch_macros::rsx! { div { class: "rinch-slider__mark-label", {text} } };
                wrapper.append_child(&label);
            }
            layer.append_child(&wrapper);
            out.push((wrapper, dot, *value));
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
    direction: Direction,
) {
    let root = root.clone();
    let handler_id = __scope.register_handler(move || {
        emitter.begin();
        let px = get_click_context().percent_x() as f64;
        emitter.change(range.at_fraction(direction.along(&root, px)));
        root.add_class(DRAGGING);

        let moving = emitter.clone();
        let (ended, cancelled) = (emitter.clone(), emitter.clone());
        let (move_root, end_root, cancel_root) = (root.clone(), root.clone(), root.clone());
        Drag::percent()
            .on_move(move |px, _py| {
                moving.change(range.at_fraction(direction.along(&move_root, px as f64)));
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

/// The WAI-ARIA slider keys on the focused slider, Left and Right read in its
/// direction. A key the slider binds is consumed even at the end of the range
/// (so an arrow does not scroll the page), and reports only when it moved the
/// value.
fn wire_keys(
    __scope: &mut RenderScope,
    root: &NodeHandle,
    range: SliderRange,
    emitter: Emitter,
    direction: Direction,
) {
    let handle = root.clone();
    let keys = __scope.register_key_handler(move |ev| {
        if ev.ctrl || ev.alt || ev.meta {
            return false;
        }
        emitter.begin();
        let rtl = direction.read(&handle);
        let Some(next) = range.keyed_in(emitter.last.get(), &ev.key, rtl) else {
            return false;
        };
        if emitter.change(next) {
            emitter.end();
        }
        true
    });
    root.set_attribute("data-onkeydown", &keys.0.to_string());
}
