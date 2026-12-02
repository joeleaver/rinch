//! rinch-dom's tests of CSS animations and transitions: keyframes, fills, easing, and what restyles and detaches do to a running one, as one test program.
//!
//! Each module here was a test program of its own (`tests/<name>.rs`) until
//! 2026-12-01. Every integration-test program is a separate link of rinch-dom
//! and its whole dependency graph, so a module costs far less build time and
//! disk than a program (the measurements are in `docs/internals/ci.md`,
//! "rinch-dom's test programs").
//!
//! What a module may not assume any more is that it is alone in its process.
//! Its tests run on the default test threads beside every other module's, so
//! process-wide state is shared: the one scan of the system fonts
//! (`fonts::system_font_scans`), `fonts::refresh_system_fonts`, the image
//! scheme registry, and anything else behind a `static`. A test that counts,
//! changes or resets such state, or sets environment variables, stays a
//! program of its own. Fonts a test registers go into its own document's
//! collection, and perf counters are per document, so those are safe here. A
//! module's relative paths start one directory down:
//! `include_bytes!("../../assets/…")`.
//!
//! `every_file_is_a_module` (below) fails for a file in this directory that no
//! `mod` line reaches: cargo would not build it, and its tests would silently
//! not run.

mod animated_cascade_tests;
mod animated_text_brush_679_tests;
mod animation_restyle_refresh_tests;
mod animation_start_gating_tests;
mod branch_helper_transition_tests;
mod display_none_animation_tests;
mod display_none_transition_tests;
mod easing_steps_linear_1564_tests;
mod filled_animation_frame_tests;
mod finished_animation_no_fill_783_tests;
mod fractional_iteration_fill_tests;
mod full_restyle_animation_refresh_tests;
mod keyframe_implicit_base_767_tests;
mod keyframe_stop_basis_tests;
mod paused_animation_frame_tests;
mod percent_spacing_inheritance_and_transition_tests;
mod pseudo_animation_keep_1023_tests;
mod reinsertion_transition_tests;
mod transition_tests;
mod visibility_transition_tests;
mod visibility_transition_two_way_tests;
mod zero_duration_infinite_animation_tests;

#[path = "../support/program_modules.rs"]
mod program_modules;

/// Every `.rs` file in this directory is declared by a `mod` line above, and
/// every `mod` line names a file that exists.
#[test]
fn every_file_is_a_module() {
    program_modules::assert_every_file_is_a_module(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/animation_and_transition"
        ),
        include_str!("main.rs"),
        16,
    );
}
