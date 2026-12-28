//! The library's part of the release tier's GPU job
//! (`.github/workflows/release.yml`), checked where no adapter is needed.

/// The job's `--lib` line states how many tests it runs. A pull request that
/// adds or removes a `gpu_` test of the library fails here, and not in the
/// release tier after it merged: the program lists its tests and runs none.
/// `tests/it/` and `tests/main_thread/` check their own lines.
#[test]
fn the_release_tier_counts_match() {
    rinch_core::test_program::assert_release_tier_counts(
        env!("CARGO_MANIFEST_DIR"),
        "../../.github/workflows/release.yml",
        "-p rinch --features gpu,video --lib",
    );
}

/// The surface worker's line, whose tests only its feature compiles.
#[cfg(surface_worker)]
#[test]
fn the_release_tier_counts_match_for_surface_workers() {
    rinch_core::test_program::assert_release_tier_counts(
        env!("CARGO_MANIFEST_DIR"),
        "../../.github/workflows/release.yml",
        "-p rinch --features gpu,video,surface-worker --lib",
    );
}
