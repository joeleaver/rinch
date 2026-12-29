//! rinch-dom's tests of scrolling, scrollable overflow and transforms.
//!
//! A module of rinch-dom's one integration-test program (`tests/it/main.rs`;
//! `docs/internals/ci.md`, "rinch-dom's test programs"). Each module here was a
//! test program of its own until 2026-12-01, and this area a program of its own
//! until 2026-12-03.

mod client_box_3212_tests;
mod contents_scroll_extent_tests;
mod deep_overflow_kept_2054_tests;
mod deep_overflow_kept_records_2054_tests;
#[cfg(feature = "software-renderer")]
mod fractional_scale_box_snap_2368_tests;
mod identity_transform_tests;
mod inline_transform_tests;
mod programmatic_scroll_event_tests;
mod rtl_scroll_container_tests;
mod scroll_clamp_after_layout_tests;
#[cfg(feature = "software-renderer")]
mod scroll_device_snap_1543_tests;
mod scroll_extents_kept_3934_tests;
#[cfg(feature = "software-renderer")]
mod scroll_range_3928_tests;
mod scroll_range_descendants_2054_tests;
mod scroll_range_margin_transform_776_tests;
mod scroll_snap_events_tests;
mod scroll_snap_tests;
mod scrollable_overflow_tests;
#[cfg(feature = "software-renderer")]
mod scrollbar_over_hoisted_1717_review_tests;
#[cfg(feature = "software-renderer")]
mod scrollbar_over_hoisted_1717_tests;
#[cfg(feature = "software-renderer")]
mod scroller_clip_cull_tests;
mod subpixel_overflow_2116_tests;
mod table_cell_scroll_range_3935_tests;
#[cfg(feature = "software-renderer")]
mod transform_3d_tests;
mod transform_interpolation_tests;
mod transform_none_2724_tests;
#[cfg(feature = "software-renderer")]
mod transformed_subtree_damage_tests;
#[cfg(feature = "software-renderer")]
mod zero_box_descendants_1696_tests;
