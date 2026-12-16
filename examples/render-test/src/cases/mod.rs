//! The test cases: each names a fixture component and the viewport it renders at.

use rinch::prelude::*;

mod buttons;
mod css;
mod data_display;
mod feedback;
mod images;
mod inputs;
mod layout;
mod navigation;
mod overlays;
mod typography;

use buttons::*;
use css::*;
use data_display::*;
use feedback::*;
use images::*;
use inputs::*;
use layout::*;
use navigation::*;
use overlays::*;
use typography::*;

pub(crate) struct TestCase {
    pub(crate) name: &'static str,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) component: fn(&mut RenderScope) -> NodeHandle,
}

pub(crate) fn test_cases() -> Vec<TestCase> {
    vec![
        // ── Buttons ──────────────────────────────────────────────────────
        TestCase {
            name: "button_variants",
            width: 800,
            height: 60,
            component: test_button_variants,
        },
        TestCase {
            name: "button_sizes",
            width: 800,
            height: 60,
            component: test_button_sizes,
        },
        TestCase {
            name: "button_colors",
            width: 800,
            height: 120,
            component: test_button_colors,
        },
        TestCase {
            name: "button_radius",
            width: 800,
            height: 60,
            component: test_button_radius,
        },
        TestCase {
            name: "button_states",
            width: 600,
            height: 60,
            component: test_button_states,
        },
        TestCase {
            name: "button_full_width",
            width: 400,
            height: 200,
            component: test_button_full_width,
        },
        TestCase {
            name: "action_icon_variants",
            width: 600,
            height: 60,
            component: test_action_icon_variants,
        },
        TestCase {
            name: "close_button",
            width: 400,
            height: 60,
            component: test_close_button,
        },
        // ── Typography ───────────────────────────────────────────────────
        TestCase {
            name: "title_levels",
            width: 600,
            height: 300,
            component: test_title_levels,
        },
        TestCase {
            name: "text_sizes",
            width: 800,
            height: 200,
            component: test_text_sizes,
        },
        TestCase {
            name: "text_weights",
            width: 600,
            height: 200,
            component: test_text_weights,
        },
        TestCase {
            name: "text_colors",
            width: 800,
            height: 200,
            component: test_text_colors,
        },
        TestCase {
            name: "text_align",
            width: 600,
            height: 150,
            component: test_text_align,
        },
        TestCase {
            name: "code_variants",
            width: 600,
            height: 150,
            component: test_code_variants,
        },
        TestCase {
            name: "kbd_variants",
            width: 600,
            height: 60,
            component: test_kbd_variants,
        },
        TestCase {
            name: "highlight_colors",
            width: 800,
            height: 60,
            component: test_highlight_colors,
        },
        TestCase {
            name: "blockquote",
            width: 600,
            height: 200,
            component: test_blockquote,
        },
        TestCase {
            name: "anchor",
            width: 600,
            height: 60,
            component: test_anchor,
        },
        // ── Inputs ───────────────────────────────────────────────────────
        TestCase {
            name: "text_input_states",
            width: 400,
            height: 350,
            component: test_text_input_states,
        },
        TestCase {
            name: "text_input_sizes",
            width: 400,
            height: 300,
            component: test_text_input_sizes,
        },
        TestCase {
            name: "textarea",
            width: 400,
            height: 200,
            component: test_textarea,
        },
        TestCase {
            name: "password_input",
            width: 400,
            height: 120,
            component: test_password_input,
        },
        TestCase {
            name: "number_input",
            width: 400,
            height: 200,
            component: test_number_input,
        },
        TestCase {
            name: "checkbox_states",
            width: 400,
            height: 200,
            component: test_checkbox_states,
        },
        TestCase {
            name: "checkbox_sizes",
            width: 600,
            height: 60,
            component: test_checkbox_sizes,
        },
        TestCase {
            name: "switch_states",
            width: 400,
            height: 200,
            component: test_switch_states,
        },
        TestCase {
            name: "switch_sizes",
            width: 600,
            height: 60,
            component: test_switch_sizes,
        },
        TestCase {
            name: "radio_group",
            width: 400,
            height: 200,
            component: test_radio_group,
        },
        TestCase {
            name: "slider_basic",
            width: 400,
            height: 120,
            component: test_slider_basic,
        },
        TestCase {
            name: "select_basic",
            width: 400,
            height: 120,
            component: test_select_basic,
        },
        TestCase {
            name: "color_swatch",
            width: 600,
            height: 60,
            component: test_color_swatch,
        },
        // ── Layout ───────────────────────────────────────────────────────
        TestCase {
            name: "stack_layout",
            width: 400,
            height: 250,
            component: test_stack_layout,
        },
        TestCase {
            name: "stack_align",
            width: 400,
            height: 250,
            component: test_stack_align,
        },
        TestCase {
            name: "group_layout",
            width: 800,
            height: 60,
            component: test_group_layout,
        },
        TestCase {
            name: "group_justify",
            width: 800,
            height: 250,
            component: test_group_justify,
        },
        TestCase {
            name: "center_component",
            width: 400,
            height: 100,
            component: test_center_component,
        },
        TestCase {
            name: "space_component",
            width: 400,
            height: 200,
            component: test_space_component,
        },
        TestCase {
            name: "container",
            width: 800,
            height: 100,
            component: test_container,
        },
        TestCase {
            name: "simple_grid",
            width: 600,
            height: 200,
            component: test_simple_grid,
        },
        TestCase {
            name: "paper_shadows",
            width: 800,
            height: 120,
            component: test_paper_shadows,
        },
        TestCase {
            name: "paper_radius",
            width: 800,
            height: 120,
            component: test_paper_radius,
        },
        TestCase {
            name: "paper_border",
            width: 400,
            height: 120,
            component: test_paper_border,
        },
        TestCase {
            name: "card_basic",
            width: 400,
            height: 200,
            component: test_card_basic,
        },
        TestCase {
            name: "card_sections",
            width: 400,
            height: 300,
            component: test_card_sections,
        },
        TestCase {
            name: "divider_variants",
            width: 600,
            height: 200,
            component: test_divider_variants,
        },
        TestCase {
            name: "fieldset",
            width: 400,
            height: 200,
            component: test_fieldset,
        },
        // ── Data Display ─────────────────────────────────────────────────
        TestCase {
            name: "badge_variants",
            width: 800,
            height: 60,
            component: test_badge_variants,
        },
        TestCase {
            name: "badge_sizes",
            width: 600,
            height: 60,
            component: test_badge_sizes,
        },
        TestCase {
            name: "badge_colors",
            width: 800,
            height: 120,
            component: test_badge_colors,
        },
        TestCase {
            name: "avatar_initials",
            width: 600,
            height: 80,
            component: test_avatar_initials,
        },
        TestCase {
            name: "avatar_sizes",
            width: 600,
            height: 80,
            component: test_avatar_sizes,
        },
        TestCase {
            name: "list_unordered",
            width: 400,
            height: 150,
            component: test_list_unordered,
        },
        TestCase {
            name: "list_ordered",
            width: 400,
            height: 150,
            component: test_list_ordered,
        },
        TestCase {
            name: "breadcrumbs",
            width: 600,
            height: 100,
            component: test_breadcrumbs,
        },
        // ── Navigation ───────────────────────────────────────────────────
        TestCase {
            name: "tabs_default",
            width: 600,
            height: 150,
            component: test_tabs_default,
        },
        TestCase {
            name: "tabs_pills",
            width: 600,
            height: 150,
            component: test_tabs_pills,
        },
        TestCase {
            name: "navlink_basic",
            width: 300,
            height: 250,
            component: test_navlink_basic,
        },
        TestCase {
            name: "navlink_colors",
            width: 300,
            height: 200,
            component: test_navlink_colors,
        },
        TestCase {
            name: "pagination_basic",
            width: 600,
            height: 60,
            component: test_pagination_basic,
        },
        TestCase {
            name: "stepper_basic",
            width: 600,
            height: 100,
            component: test_stepper_basic,
        },
        TestCase {
            name: "accordion_basic",
            width: 400,
            height: 250,
            component: test_accordion_basic,
        },
        // ── Feedback ─────────────────────────────────────────────────────
        TestCase {
            name: "alert_colors",
            width: 600,
            height: 350,
            component: test_alert_colors,
        },
        TestCase {
            name: "alert_variants",
            width: 600,
            height: 300,
            component: test_alert_variants,
        },
        TestCase {
            name: "loader_types",
            width: 600,
            height: 80,
            component: test_loader_types,
        },
        TestCase {
            name: "loader_sizes",
            width: 600,
            height: 80,
            component: test_loader_sizes,
        },
        TestCase {
            name: "loader_colors",
            width: 600,
            height: 60,
            component: test_loader_colors,
        },
        TestCase {
            name: "progress_basic",
            width: 600,
            height: 100,
            component: test_progress_basic,
        },
        TestCase {
            name: "progress_colors",
            width: 600,
            height: 150,
            component: test_progress_colors,
        },
        TestCase {
            name: "skeleton_patterns",
            width: 400,
            height: 300,
            component: test_skeleton_patterns,
        },
        TestCase {
            name: "notification_basic",
            width: 400,
            height: 250,
            component: test_notification_basic,
        },
        // ── Overlays (static states) ─────────────────────────────────────
        TestCase {
            name: "tooltip_positions",
            width: 600,
            height: 150,
            component: test_tooltip_positions,
        },
        TestCase {
            name: "modal_static",
            width: 600,
            height: 400,
            component: test_modal_static,
        },
        TestCase {
            name: "loading_overlay",
            width: 400,
            height: 200,
            component: test_loading_overlay,
        },
        // ── CSS Primitives ───────────────────────────────────────────────
        TestCase {
            name: "css_borders",
            width: 800,
            height: 200,
            component: test_css_borders,
        },
        TestCase {
            name: "css_border_radius",
            width: 800,
            height: 200,
            component: test_css_border_radius,
        },
        TestCase {
            name: "css_shadows",
            width: 800,
            height: 200,
            component: test_css_shadows,
        },
        TestCase {
            name: "css_gradients",
            width: 800,
            height: 200,
            component: test_css_gradients,
        },
        TestCase {
            name: "css_opacity",
            width: 800,
            height: 100,
            component: test_css_opacity,
        },
        TestCase {
            name: "css_transforms",
            width: 800,
            height: 200,
            component: test_css_transforms,
        },
        TestCase {
            name: "css_overflow",
            width: 400,
            height: 150,
            component: test_css_overflow,
        },
        TestCase {
            name: "css_flexbox",
            width: 600,
            height: 300,
            component: test_css_flexbox,
        },
        // ── Images ─────────────────────────────────────────────────────
        TestCase {
            name: "image_object_fit",
            width: 800,
            height: 400,
            component: test_image_object_fit,
        },
        TestCase {
            name: "image_sizing",
            width: 600,
            height: 400,
            component: test_image_sizing,
        },
    ]
}
