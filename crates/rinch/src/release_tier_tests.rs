//! The library's part of the release tier's GPU job
//! (`.github/workflows/release.yml`), checked where no adapter is needed.

/// The job's `--lib` line states how many tests it runs. A pull request that
/// adds or removes a `gpu_` test of the library fails here, and not in the
/// release tier after it merged: the program lists its tests and runs none.
/// `tests/it/` and `tests/main_thread/` check their own lines.
#[test]
fn the_release_tier_counts_match() {
    rinch_core::test_program::assert_release_tier_counts(
        ".",
        "../../.github/workflows/release.yml",
        "-p rinch --features gpu,video --lib",
    );
}

/// Every GPU test of the library is run by one of the job's lines (#3899).
/// Those left out only print, or read RADV's own memory counters.
#[test]
fn the_release_tier_runs_every_gpu_test() {
    rinch_core::test_program::assert_release_tier_runs_gpu_tests(
        ".",
        "../../.github/workflows/release.yml",
        &[
            "-p rinch --features gpu,video --lib",
            "-p rinch --features gpu,video,surface-worker --lib",
        ],
        &[
            "app::tests::gpu_encoder_pool_2688_tests::gtt_an_idle_presenter_does_not_climb_probe_2688",
            "app::tests::gpu_encoder_pool_2688_tests::gtt_back_to_back_frames_stop_climbing_probe_2688",
            "app::tests::gpu_encoder_pool_2688_tests::no_frame_limit_probe_2688",
            "app::tests::gpu_partial_frame_1718_tests::gpu_hover_probe",
            "app::tests::gpu_text_aa_2286_tests::lcd_cost_probe_2286",
            "app::tests::gpu_text_aa_2286_tests::text_aa_cost_probe_2286",
            "render_surface::split_runtime_1865_tests::split_runtime_in_scene_idle_probe",
            "render_surface::split_runtime_1865_tests::split_runtime_scratch_cost_probe",
            "shell::split_compositor_1865_tests::split_composite_cost_probe",
            "shell::split_compositor_1865_tests::split_multi_video_cost_probe",
            "shell::split_slices_1865_tests::split_slice_shift_probe",
        ],
    );
}

/// The surface worker's line, whose tests only its feature compiles.
#[cfg(surface_worker)]
#[test]
fn the_release_tier_counts_match_for_surface_workers() {
    rinch_core::test_program::assert_release_tier_counts(
        ".",
        "../../.github/workflows/release.yml",
        "-p rinch --features gpu,video,surface-worker --lib",
    );
}
