//! rinch-dom's tests of clipping, stacking, damage and the paint culls.
//!
//! A module of rinch-dom's one integration-test program (`tests/it/main.rs`;
//! `docs/internals/ci.md`, "rinch-dom's test programs"). Each module here was a
//! test program of its own until 2026-12-01, and this area a program of its own
//! until 2026-12-03.

mod clip_chain_tests;
#[cfg(feature = "software-renderer")]
mod clip_elision_inline_background_1762_tests;
#[cfg(feature = "software-renderer")]
mod clip_elision_shifted_ink_1817_tests;
mod clip_elision_tests;
mod clip_predicate_tests;
#[cfg(feature = "software-renderer")]
mod damage_attribution_s4_tests;
#[cfg(feature = "software-renderer")]
mod damage_clip_pipeline_tests;
mod display_contents_stacking_tests;
mod game_viewport_base_split_1866_tests;
#[cfg(feature = "software-renderer")]
mod hidden_subtree_cull_2137_tests;
#[cfg(feature = "software-renderer")]
mod highlight_owner_2666_tests;
#[cfg(feature = "software-renderer")]
mod inline_filter_damage_2869_tests;
#[cfg(feature = "software-renderer")]
mod moved_static_subtree_damage_2222_tests;
#[cfg(feature = "software-renderer")]
mod negative_layer_3982_tests;
#[cfg(feature = "software-renderer")]
mod nowrap_alignment_damage_1237_tests;
#[cfg(feature = "software-renderer")]
mod offscreen_cull_tests;
#[cfg(feature = "software-renderer")]
mod one_draw_per_box_tests;
#[cfg(feature = "software-renderer")]
mod opacity_layer_clip_tests;
#[cfg(feature = "software-renderer")]
mod overflow_damage_tests;
#[cfg(feature = "software-renderer")]
mod paint_layout_agreement_tests;
#[cfg(feature = "software-renderer")]
mod partial_repaint_fuzz_tests;
#[cfg(feature = "software-renderer")]
mod positioned_row_cull_1719_tests;
#[cfg(feature = "software-renderer")]
mod read_only_highlight_tests;
#[cfg(feature = "software-renderer")]
mod selection_highlight_tiling_1106_tests;
mod split_cpu_frames_3894_tests;
mod split_surface_painter_1865_tests;
#[cfg(feature = "software-renderer")]
mod stacking_tests;
#[cfg(feature = "software-renderer")]
mod text_line_cull_2314_tests;
#[cfg(feature = "software-renderer")]
mod text_restyle_damage_2734_tests;
#[cfg(feature = "software-renderer")]
mod viewport_hole_rounded_corner_1030_tests;
mod window_tiles_tests;
#[cfg(feature = "software-renderer")]
mod zero_collapsed_clip_tests;
