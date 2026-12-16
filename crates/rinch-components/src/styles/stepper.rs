pub fn styles() -> String {
    r#"
/* Stepper base */
.rinch-stepper {
    display: flex;
    flex-direction: column;
}

/* Stepper steps container */
.rinch-stepper__steps {
    display: flex;
    gap: var(--rinch-spacing-md);
}

.rinch-stepper--horizontal .rinch-stepper__steps {
    flex-direction: row;
    align-items: flex-start;
}

.rinch-stepper--vertical .rinch-stepper__steps {
    flex-direction: column;
}

/* Stepper step */
.rinch-stepper__step {
    display: flex;
    flex: 1;
    position: relative;
}

.rinch-stepper--horizontal .rinch-stepper__step {
    flex-direction: column;
    align-items: center;
}

.rinch-stepper--vertical .rinch-stepper__step {
    flex-direction: row;
    align-items: flex-start;
    gap: var(--rinch-spacing-sm);
}

/* Last step has no separator flex */
.rinch-stepper__step:last-child {
    flex: 0;
}

/* Step icon */
.rinch-stepper__step-icon {
    display: flex;
    align-items: center;
    justify-content: center;
    width: var(--rinch-stepper-icon-size, 2.25rem);
    height: var(--rinch-stepper-icon-size, 2.25rem);
    border-radius: 50%;
    background-color: var(--rinch-color-default);
    color: var(--rinch-color-dimmed);
    font-size: var(--rinch-font-size-sm);
    font-weight: 600;
    flex-shrink: 0;
    transition: background-color 150ms ease, color 150ms ease;
    z-index: 1;
}

.rinch-stepper__step-icon svg {
    width: 60%;
    height: 60%;
}

/* An icon a step rendered for a state its parent Stepper might move it into,
   left in the box for the parent to promote (issue #709) — and, since #716,
   also where the parent parks a glyph the step stopped drawing, against a
   later insertion or reorder moving it back. The parent keeps every one of
   them while the step's state is its to derive, and drops them all for a step
   that named its own state, so what remains here never paints; it carries
   `display: none` inline as well, so a StepperStep with no Stepper above it is
   right even where this sheet is not loaded. */
.rinch-stepper__step-icon-alt {
    display: none;
}

/* Completed step. `--rinch-stepper-icon-text` recolours the glyph on the
   filled icon (issue #2195). */
.rinch-stepper__step--completed .rinch-stepper__step-icon {
    background-color: var(--rinch-stepper-color, var(--rinch-primary-color));
    color: var(--rinch-stepper-icon-text, var(--rinch-stepper-contrast, var(--rinch-primary-color-contrast, white)));
}

/* Progress (current) step. `--rinch-stepper-ring` replaces the focus ring
   around it (a `box-shadow` value; `none` drops it). */
.rinch-stepper__step--progress .rinch-stepper__step-icon {
    background-color: var(--rinch-stepper-color, var(--rinch-primary-color));
    color: var(--rinch-stepper-icon-text, var(--rinch-stepper-contrast, var(--rinch-primary-color-contrast, white)));
    box-shadow: var(--rinch-stepper-ring, 0 0 0 4px color-mix(in srgb, var(--rinch-stepper-color, var(--rinch-primary-color)) 20%, transparent));
}

/* Step body */
.rinch-stepper__step-body {
    display: flex;
    flex-direction: column;
    text-align: center;
    margin-top: var(--rinch-spacing-xs);
}

/* A vertical step's body takes the row's width beside the icon, so content
   shown in it (`content_for_active_only: false`) has the room a timeline
   entry has, not just its label's. */
.rinch-stepper--vertical .rinch-stepper__step-body {
    text-align: left;
    margin-top: 0;
    padding-top: 0.25rem;
    flex: 1;
    min-width: 0;
}

/* Step label */
.rinch-stepper__step-label {
    font-size: var(--rinch-font-size-sm);
    font-weight: 500;
    color: var(--rinch-color-text);
}

.rinch-stepper__step--inactive .rinch-stepper__step-label {
    color: var(--rinch-color-dimmed);
}

/* Step description */
.rinch-stepper__step-description {
    font-size: var(--rinch-font-size-xs);
    color: var(--rinch-color-dimmed);
    margin-top: 0.125rem;
}

/* Step content: the last child of the step's body. Hidden inside its step;
   the Stepper moves the active step's content into `.rinch-stepper__content`,
   below the steps, where it shows (issue #2195, Mantine's layout).

   With `content_for_active_only: false` the stepper carries
   `--content-in-steps`, moves nothing, and every step shows its content in
   place, under its label: in a vertical stepper beside the icon and its
   connector (a timeline), in a horizontal one in the step's centred column,
   which is then at least as wide as the content. The choice travels as a custom property each stepper sets for its own
   subtree, so a stepper nested in another's step content follows its own
   setting, not the outer one's (a descendant selector would reach into it). */
.rinch-stepper {
    --rinch-stepper-step-content-display: none;
}

.rinch-stepper--content-in-steps {
    --rinch-stepper-step-content-display: block;
}

.rinch-stepper__step-content {
    display: var(--rinch-stepper-step-content-display, none);
}

.rinch-stepper__content > .rinch-stepper__step-content {
    display: block;
    padding-top: var(--rinch-spacing-md);
}

.rinch-stepper__step-body > .rinch-stepper__step-content {
    margin-top: var(--rinch-spacing-xs);
}

/* A step with no children has nothing to show and takes no room, in the
   region or in its step. After the region's rule, which it must win. */
.rinch-stepper__step-content:empty {
    display: none;
}

/* Separator line */
.rinch-stepper__separator {
    position: absolute;
    background-color: var(--rinch-color-border);
    transition: background-color 150ms ease;
}

.rinch-stepper--horizontal .rinch-stepper__separator {
    top: calc(var(--rinch-stepper-icon-size, 2.25rem) / 2);
    left: calc(50% + var(--rinch-stepper-icon-size, 2.25rem) / 2 + 0.5rem);
    right: calc(-50% + var(--rinch-stepper-icon-size, 2.25rem) / 2 + 0.5rem);
    height: 2px;
}

.rinch-stepper--vertical .rinch-stepper__separator {
    left: calc(var(--rinch-stepper-icon-size, 2.25rem) / 2 - 1px);
    top: calc(var(--rinch-stepper-icon-size, 2.25rem) + 0.5rem);
    bottom: calc(-0.5rem);
    width: 2px;
}

.rinch-stepper__step:last-child .rinch-stepper__separator {
    display: none;
}

/* Completed separator */
.rinch-stepper__step--completed .rinch-stepper__separator {
    background-color: var(--rinch-stepper-color, var(--rinch-primary-color));
}

/* Clickable step (issue #737: the whole step is interactive now, not just
   the icon — it is what carries `tabindex`/`data-rid`) */
.rinch-stepper__step--clickable {
    cursor: pointer;
}

.rinch-stepper__step--clickable .rinch-stepper__step-icon:hover {
    opacity: 0.9;
}

.rinch-stepper__step--clickable:focus-visible {
    outline: var(--rinch-focus-ring-width, 2px) solid var(--rinch-stepper-color, var(--rinch-primary-color));
    outline-offset: 2px;
}

/* Disabled step (issue #737) */
.rinch-stepper__step--disabled {
    cursor: not-allowed;
}

.rinch-stepper__step--disabled .rinch-stepper__step-icon {
    opacity: 0.5;
}

/* Loading state */
.rinch-stepper__step--loading .rinch-stepper__step-icon {
    background-color: transparent;
}

.rinch-stepper__loader {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 60%;
    height: 60%;
    color: var(--rinch-stepper-color, var(--rinch-primary-color));
}
.rinch-stepper__loader .rinch-loader {
    width: 100%;
    height: 100%;
    color: inherit;
}
.rinch-stepper__loader .rinch-loader__oval {
    border-width: 2px;
}

/* Size variants */
.rinch-stepper--xs { --rinch-stepper-icon-size: 1.5rem; }
.rinch-stepper--xs .rinch-stepper__step-label { font-size: var(--rinch-font-size-xs); }
.rinch-stepper--xs .rinch-stepper__step-description { font-size: 0.625rem; }

.rinch-stepper--sm { --rinch-stepper-icon-size: 1.875rem; }
.rinch-stepper--sm .rinch-stepper__step-label { font-size: var(--rinch-font-size-xs); }

.rinch-stepper--lg { --rinch-stepper-icon-size: 2.75rem; }
.rinch-stepper--lg .rinch-stepper__step-label { font-size: var(--rinch-font-size-md); }

.rinch-stepper--xl { --rinch-stepper-icon-size: 3.25rem; }
.rinch-stepper--xl .rinch-stepper__step-label { font-size: var(--rinch-font-size-lg); }

/* Radius variants */
.rinch-stepper--radius-xs .rinch-stepper__step-icon { border-radius: var(--rinch-radius-xs); }
.rinch-stepper--radius-sm .rinch-stepper__step-icon { border-radius: var(--rinch-radius-sm); }
.rinch-stepper--radius-md .rinch-stepper__step-icon { border-radius: var(--rinch-radius-md); }
.rinch-stepper--radius-lg .rinch-stepper__step-icon { border-radius: var(--rinch-radius-lg); }
.rinch-stepper--radius-xl .rinch-stepper__step-icon { border-radius: var(--rinch-radius-xl); }

/* Completed state content (issue #2195). The Stepper moves it into
   `.rinch-stepper__content`, where it is hidden until `active` is past the
   last step and the region carries `--completed`. Outside a Stepper it shows
   as is. */
.rinch-stepper__completed {
    padding: var(--rinch-spacing-md);
    text-align: center;
}

.rinch-stepper__steps .rinch-stepper__completed,
.rinch-stepper__content > .rinch-stepper__completed {
    display: none;
}

.rinch-stepper__content--completed > .rinch-stepper__completed {
    display: block;
}
"#.to_string()
}

/// Classes that make this sheet needed (`super::CATALOG`, #3315).
pub const TRIGGERS: &[&str] = &["rinch-stepper"];
