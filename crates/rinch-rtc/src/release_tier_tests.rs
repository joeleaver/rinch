//! The count of the release tier's VP8 job (`vp8-bindings` in
//! `.github/workflows/release.yml`), checked before a merge.

/// The job's line states how many tests its filter runs, so a pull request
/// that adds or removes one of them fails here and not in the release tier
/// after it merged: the program lists its tests and runs none.
///
/// The job builds with `media-cisco-openh264`, the per-PR tier with `media`.
/// The listing is the same as long as no VP8 test is gated on either. This
/// test's own name keeps clear of the job's filter.
#[test]
fn the_release_tier_counts_match() {
    rinch_core::test_program::assert_release_tier_counts(
        ".",
        "../../.github/workflows/release.yml",
        "-p rinch-rtc --features media-cisco-openh264,media-vp8 --lib",
    );
}
