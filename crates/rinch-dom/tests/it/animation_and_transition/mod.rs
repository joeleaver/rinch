//! rinch-dom's tests of CSS animations and transitions: keyframes, fills, easing, and what restyles and detaches do to a running one.
//!
//! A module of rinch-dom's one integration-test program (`tests/it/main.rs`;
//! `docs/internals/ci.md`, "rinch-dom's test programs"). Each module here was a
//! test program of its own until 2026-12-01, and this area a program of its own
//! until 2026-12-03.

mod animated_cascade_tests;
#[cfg(feature = "software-renderer")]
mod animated_text_brush_679_tests;
mod animation_frame_skip_3318_tests;
mod animation_restyle_refresh_tests;
mod animation_start_gating_tests;
#[cfg(feature = "software-renderer")]
mod branch_helper_transition_tests;
mod diff_value_kinds_2051_tests;
#[cfg(feature = "software-renderer")]
mod display_none_animation_tests;
#[cfg(feature = "software-renderer")]
mod display_none_transition_tests;
#[cfg(feature = "software-renderer")]
mod easing_steps_linear_1564_tests;
mod em_transition_beside_font_size_3919_tests;
#[cfg(feature = "software-renderer")]
mod filled_animation_frame_tests;
#[cfg(feature = "software-renderer")]
mod finished_animation_no_fill_783_tests;
mod finished_fill_cascade_3912_tests;
#[cfg(feature = "software-renderer")]
mod fractional_iteration_fill_tests;
mod full_restyle_animation_refresh_tests;
mod hidden_transition_3971_tests;
mod important_over_animation_3958_tests;
mod keyframe_implicit_base_767_tests;
mod keyframe_stop_basis_tests;
mod nested_relative_stops_3914_tests;
#[cfg(feature = "software-renderer")]
mod paused_animation_frame_tests;
mod percent_spacing_inheritance_and_transition_tests;
mod property_value_3921_tests;
#[cfg(feature = "software-renderer")]
mod pseudo_animation_keep_1023_tests;
mod pseudo_full_restyle_3433_tests;
#[cfg(feature = "software-renderer")]
mod reinsertion_transition_tests;
mod second_animated_value_3917_tests;
mod sparse_tick_twin_3917_tests;
mod transition_tests;
mod transitionability_3320_tests;
#[cfg(feature = "software-renderer")]
mod visibility_transition_tests;
#[cfg(feature = "software-renderer")]
mod visibility_transition_two_way_tests;
#[cfg(feature = "software-renderer")]
mod zero_duration_infinite_animation_tests;
