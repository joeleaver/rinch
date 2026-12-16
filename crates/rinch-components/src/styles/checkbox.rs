pub fn styles() -> String {
    r#"
/* Checkbox wrapper */
.rinch-checkbox {
    display: inline-flex;
    align-items: center;
    gap: var(--rinch-spacing-sm);
    cursor: pointer;
    user-select: none;
    position: relative;
}

.rinch-checkbox--disabled {
    cursor: not-allowed;
    opacity: 0.6;
}

/* Hide native checkbox but keep it interactive */
.rinch-checkbox__input {
    position: absolute;
    opacity: 0;
    width: 1.25rem;
    height: 1.25rem;
    margin: 0;
    cursor: pointer;
    z-index: 1;
}

/* Custom checkbox box */
.rinch-checkbox__box {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 1.25rem;
    height: 1.25rem;
    border: 1px solid var(--rinch-color-border);
    border-radius: var(--rinch-radius-xs);
    background-color: var(--rinch-color-surface);
    transition: all 150ms ease;
    flex-shrink: 0;
}

/* Checked state via class */
.rinch-checkbox--checked .rinch-checkbox__box {
    background-color: var(--rinch-primary-color);
    border-color: var(--rinch-primary-color);
}

/* The keyboard focus ring: `:focus-visible`, as Mantine keys it. A press
   focuses the hidden input (Chrome's mousedown does, and so does desktop
   since #3730), and `:focus` drew the ring on every click (#3739). */
.rinch-checkbox__input:focus-visible + .rinch-checkbox__box {
    box-shadow: 0 0 0 var(--rinch-focus-ring-width, 2px) var(--rinch-color-focus-ring);
}

/* Checkmark icon inside box */
.rinch-checkbox__icon {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 0.75rem;
    height: 0.75rem;
    color: var(--rinch-primary-color-contrast, white);
    opacity: 0;
    transform: scale(0.5);
    transition: all 150ms ease;
}

.rinch-checkbox__icon svg {
    width: 100%;
    height: 100%;
}

.rinch-checkbox--checked .rinch-checkbox__icon {
    opacity: 1;
    /* `none`, not `scale(1)`: an identity transform is still a stacking
       context (#415), and `none` interpolates with the hidden state's
       function exactly as the identity does. */
    transform: none;
}

/* Checkbox label */
.rinch-checkbox__label {
    font-size: var(--rinch-font-size-sm);
    color: var(--rinch-color-text);
    white-space: nowrap;
}

/* Label + description column. Present whenever either is set, so a checkbox
   with only a label is one span deeper than it used to be and looks the same:
   a column of one is the row it replaced. */
.rinch-checkbox__body {
    display: flex;
    flex-direction: column;
    gap: 0.125rem;
}

.rinch-checkbox__description {
    font-size: var(--rinch-font-size-xs);
    color: var(--rinch-color-dimmed);
}

/* Only a checkbox that has a description changes its cross-axis alignment:
   centring a 1.25rem box on a two-line body puts it beside the gap between the
   lines. A label-only checkbox keeps the centring it has always had. */
.rinch-checkbox--with-description {
    align-items: flex-start;
}

/* Checkbox sizes - matches Mantine: xs=16px, sm=20px, md=24px, lg=30px */
.rinch-checkbox--xs .rinch-checkbox__box { width: 1rem; height: 1rem; }
.rinch-checkbox--xs .rinch-checkbox__icon { width: 0.625rem; height: 0.625rem; }
.rinch-checkbox--xs .rinch-checkbox__label { font-size: var(--rinch-font-size-xs); }

.rinch-checkbox--sm .rinch-checkbox__box { width: 1.25rem; height: 1.25rem; }
.rinch-checkbox--sm .rinch-checkbox__icon { width: 0.75rem; height: 0.75rem; }

/* Default md size is in .rinch-checkbox__box above: 1.25rem */

.rinch-checkbox--md .rinch-checkbox__box { width: 1.5rem; height: 1.5rem; }
.rinch-checkbox--md .rinch-checkbox__icon { width: 0.875rem; height: 0.875rem; }

.rinch-checkbox--lg .rinch-checkbox__box { width: 1.875rem; height: 1.875rem; }
.rinch-checkbox--lg .rinch-checkbox__icon { width: 1.125rem; height: 1.125rem; }
.rinch-checkbox--lg .rinch-checkbox__label { font-size: var(--rinch-font-size-md); }

/* Indeterminate state */
.rinch-checkbox--indeterminate .rinch-checkbox__box {
    background-color: var(--rinch-primary-color);
    border-color: var(--rinch-primary-color);
}

.rinch-checkbox--indeterminate .rinch-checkbox__icon {
    opacity: 1;
    transform: none;
}
"#
    .to_string()
}

/// Classes that make this sheet needed (`super::CATALOG`, #3315).
pub const TRIGGERS: &[&str] = &["rinch-checkbox"];
