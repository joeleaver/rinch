pub fn styles() -> String {
    r#"
/* Slider base - clickable container */
.rinch-slider {
    position: relative;
    display: flex;
    align-items: center;
    width: 100%;
    height: 1.5rem;
    touch-action: none;
    user-select: none;
    cursor: pointer;
}

/* Slider track - pointer-events: none so clicks pass through to container */
.rinch-slider__track {
    position: absolute;
    left: 0;
    right: 0;
    width: 100%;
    background-color: var(--rinch-color-default);
    border-radius: var(--rinch-radius-xl);
    overflow: hidden;
    pointer-events: none;
}

/* Slider bar (filled portion) - pointer-events: none so clicks pass through.
   Uses transform: scaleX() instead of width for paint-only updates (no Taffy relayout). */
.rinch-slider__bar {
    position: absolute;
    top: 0;
    left: 0;
    height: 100%;
    width: 100%;
    background-color: var(--rinch-slider-color, var(--rinch-primary-color));
    border-radius: inherit;
    pointer-events: none;
    transform-origin: left;
    transform: scaleX(0);
}

/* Slider thumb wrapper - full-width container for transform-based positioning.
   Uses translateX() instead of left for paint-only updates (no Taffy relayout).
   It stands before the track and its end edge is moved to the value, so it
   never reaches past the track's end, where it would be scrollable overflow. */
.rinch-slider__thumb-wrapper {
    position: absolute;
    left: -100%;
    width: 100%;
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    pointer-events: none;
    z-index: 1;
}

/* Invisible click overlay - captures all mouse events for the slider */
.rinch-slider__overlay {
    position: absolute;
    top: 0;
    left: 0;
    width: 100%;
    height: 100%;
    z-index: 10;
    cursor: pointer;
}

/* Zero-width anchor that centers thumb + label on the wrapper's translated position */
.rinch-slider__thumb-anchor {
    width: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
}

/* Slider thumb; its children (an icon) centred in it */
.rinch-slider__thumb {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 1rem;
    height: 1rem;
    background-color: var(--rinch-slider-color, var(--rinch-primary-color));
    border: 4px solid var(--rinch-color-surface);
    border-radius: 50%;
    box-shadow: var(--rinch-shadow-sm);
}

/* The slider is the Tab stop (role="slider"); its focus ring is drawn on the
   thumb, where Mantine draws it. */
.rinch-slider:focus-visible {
    outline: none;
}

.rinch-slider:focus-visible .rinch-slider__thumb {
    outline: var(--rinch-focus-ring-width, 2px) solid var(--rinch-slider-color, var(--rinch-primary-color));
    outline-offset: 2px;
}

/* `inverted`: the bar fills from the thumb to the end. */
.rinch-slider--inverted .rinch-slider__bar {
    transform-origin: right;
}

/* Right to left (#3666): the track runs from max on the left to min on the
   right, so the bar grows from the right (from the left when inverted). */
.rinch-slider--rtl .rinch-slider__bar {
    transform-origin: right;
}

.rinch-slider--rtl .rinch-slider__thumb-wrapper {
    left: 100%;
}

.rinch-slider--rtl.rinch-slider--inverted .rinch-slider__bar {
    transform-origin: left;
}

/* Marks: a layer the track's width, each mark a zero-width box at its value
   centring its dot and label. */
.rinch-slider__marks {
    position: absolute;
    left: 0;
    right: 0;
    top: 50%;
    height: 0;
    pointer-events: none;
}

.rinch-slider__mark-wrapper {
    position: absolute;
    top: 0;
    width: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
}

.rinch-slider__mark {
    flex-shrink: 0;
    width: 0.5rem;
    height: 0.5rem;
    margin-top: -0.25rem;
    border-radius: 50%;
    background-color: var(--rinch-color-surface);
    border: 2px solid var(--rinch-color-default);
    box-sizing: border-box;
}

.rinch-slider__mark--filled {
    border-color: var(--rinch-slider-color, var(--rinch-primary-color));
}

.rinch-slider__mark-label {
    margin-top: 0.5rem;
    font-size: var(--rinch-font-size-sm);
    color: var(--rinch-color-dimmed);
    white-space: nowrap;
}

.rinch-slider--with-mark-labels {
    margin-bottom: 1.5rem;
}

/* Slider label (tooltip) */
.rinch-slider__label {
    position: absolute;
    bottom: 100%;
    margin-bottom: 0.5rem;
    padding: 0.25rem 0.5rem;
    background-color: var(--rinch-color-text);
    color: var(--rinch-color-body);
    font-size: var(--rinch-font-size-xs);
    border-radius: var(--rinch-radius-sm);
    white-space: nowrap;
    opacity: 0;
    transform: translateY(0.25rem);
    transition: opacity 150ms ease, transform 150ms ease;
    pointer-events: none;
}

/* Shown on hover, during a drag and with keyboard focus only when
   `show_label_on_hover` is on (#2185: the hover rule used to apply whenever a
   label existed), and always with `label_always_on`. */
.rinch-slider--label-on-hover:hover .rinch-slider__label,
.rinch-slider--label-on-hover:focus-visible .rinch-slider__label,
.rinch-slider--label-on-hover.rinch-slider--dragging .rinch-slider__label,
.rinch-slider--label-always-on .rinch-slider__label {
    opacity: 1;
    /* `none`, not `translateY(0)`: an identity transform is still a stacking
       context (#415), and `none` interpolates with the hidden state's
       function exactly as the identity does. */
    transform: none;
}

/* Slider sizes */
.rinch-slider--xs .rinch-slider__track { height: 0.25rem; }
.rinch-slider--xs .rinch-slider__thumb { width: 0.75rem; height: 0.75rem; border-width: 3px; }

.rinch-slider--sm .rinch-slider__track { height: 0.375rem; }
.rinch-slider--sm .rinch-slider__thumb { width: 0.875rem; height: 0.875rem; }

.rinch-slider--md .rinch-slider__track { height: 0.5rem; }

.rinch-slider--lg .rinch-slider__track { height: 0.625rem; }
.rinch-slider--lg .rinch-slider__thumb { width: 1.25rem; height: 1.25rem; }

.rinch-slider--xl .rinch-slider__track { height: 0.75rem; }
.rinch-slider--xl .rinch-slider__thumb { width: 1.5rem; height: 1.5rem; }

/* Slider radius */
.rinch-slider--radius-xs .rinch-slider__track { border-radius: var(--rinch-radius-xs); }
.rinch-slider--radius-sm .rinch-slider__track { border-radius: var(--rinch-radius-sm); }
.rinch-slider--radius-md .rinch-slider__track { border-radius: var(--rinch-radius-md); }
.rinch-slider--radius-lg .rinch-slider__track { border-radius: var(--rinch-radius-lg); }
.rinch-slider--radius-xl .rinch-slider__track { border-radius: var(--rinch-radius-xl); }

/* Slider disabled */
.rinch-slider--disabled {
    opacity: 0.6;
    pointer-events: none;
    cursor: default;
}
"#
    .to_string()
}

/// Classes that make this sheet needed (`super::CATALOG`, #3315).
pub const TRIGGERS: &[&str] = &["rinch-slider"];
