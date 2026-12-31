//! `rinch`'s integration tests that need the process's registered main thread:
//! embedded `RinchContext`s (`RinchContext::new` registers its thread as the
//! main thread, process-wide), a worker's `run_on_main_thread`, and the
//! main-thread queue drained by one thread only. One program, one module per
//! former test file (`docs/internals/ci.md`, "rinch's test programs").
//!
//! **A program of its own** beside `tests/it/`: there, `TestApp`s run as host
//! threads in parallel and drain the process-wide main-thread queue, which
//! would run the closures queued here on their threads; and a registered main
//! thread is a different process from the one `testing_parallel_send_2778`
//! pins. Here every test body runs on one shared UI thread
//! (`ui_thread::on_ui_thread`), registered as the main thread before the first
//! test; no module may make a desktop runtime (`App::run`) or a `TestApp`.

#[cfg(all(feature = "windowing", feature = "clipboard"))]
mod editor_paste_hook;
#[cfg(feature = "gpu-renderer")]
mod embed_bump_reports_2466;
#[cfg(all(
    feature = "windowing",
    any(feature = "gpu-renderer", feature = "embed")
))]
mod embed_caret_blink;
#[cfg(all(
    feature = "windowing",
    any(feature = "gpu-renderer", feature = "embed")
))]
mod embed_caret_blink_clock_leak;
#[cfg(all(
    feature = "windowing",
    any(feature = "gpu-renderer", feature = "embed")
))]
mod embed_caret_blink_two_contexts;
#[cfg(feature = "gpu-renderer")]
mod embed_clip_tiles_4013;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_deferred_context_root_1032;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_devtools_keys_2689;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_doc_forget_2797;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_drag_release;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_drop_minting_732;
#[cfg(all(
    feature = "windowing",
    any(feature = "gpu-renderer", feature = "embed")
))]
mod embed_editor_selection;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_fonts_2101_2102;
#[cfg(feature = "gpu-renderer")]
mod embed_frames_in_flight_2688;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_game_viewport_base_layer_1866;
#[cfg(feature = "gpu-renderer")]
mod embed_host_texture_2082;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_ime_state_1147;
#[cfg(all(
    any(feature = "gpu-renderer", feature = "embed"),
    feature = "clipboard"
))]
mod embed_input_paste;
#[cfg(feature = "gpu-renderer")]
mod embed_partial_3933;
#[cfg(feature = "gpu-renderer")]
mod embed_partial_3933_plan;
#[cfg(feature = "gpu-renderer")]
mod embed_partial_probe_3933;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_render_surface;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_render_surface_pacing_1768;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_render_surface_two_contexts;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_scale_factor;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_scene_no_surface;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_scroll_request_1145;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_select_wants_keyboard_548_review;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_tab_regression_548_review;
#[cfg(all(
    feature = "windowing",
    any(feature = "gpu-renderer", feature = "embed")
))]
mod embed_title_tooltip_review_1652;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_update_in_batch_3962;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_wants_keyboard_node_focus;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod embed_wheel_glide_2287;
#[cfg(all(feature = "embed", feature = "windowing"))]
mod embed_window_requests_2801;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod game_viewport_input;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod input_routing;
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
mod multi_context;
// The shared UI thread, for every module above that is built: each is
// gated on one of these features (or a narrower set), and with none of them
// (`--features components,theme`) the program holds no test that needs it.
#[cfg(any(
    feature = "gpu-renderer",
    feature = "embed",
    feature = "windowing",
    feature = "worker"
))]
mod ui_thread;
#[cfg(feature = "windowing")]
mod video_sink_offthread_drop;
#[cfg(all(
    feature = "windowing",
    any(feature = "gpu-renderer", feature = "embed")
))]
mod window_component_2416;
#[cfg(feature = "worker")]
mod worker_1772;
#[cfg(feature = "worker")]
mod worker_tasks_3908;

/// Every file under `tests/main_thread/` is reached by a `mod` line: cargo builds
/// only those, so a file without one would silently never run.
#[test]
fn every_file_is_a_module() {
    rinch_core::test_program::assert_every_file_is_a_module_in(".", "tests/main_thread", 30);
}

/// The count on each line of the release tier's GPU job that runs this
/// program is the number of tests it runs (`tests/it/main.rs`'s test of the
/// same name says more). Under the `cfg` of the modules those lines name.
#[cfg(all(feature = "gpu-renderer", target_os = "linux"))]
#[test]
fn the_release_tier_counts_match() {
    rinch_core::test_program::assert_release_tier_counts(
        ".",
        "../../.github/workflows/release.yml",
        "-p rinch --features gpu,video --test main_thread",
    );
}

/// Every GPU test of this program is run by one of the job's lines (#3899).
#[cfg(all(feature = "gpu-renderer", target_os = "linux"))]
#[test]
fn the_release_tier_runs_every_gpu_test() {
    rinch_core::test_program::assert_release_tier_runs_gpu_tests(
        ".",
        "../../.github/workflows/release.yml",
        &["-p rinch --features gpu,video --test main_thread"],
        &[],
    );
}
