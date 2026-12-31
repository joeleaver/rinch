//! rinch-dom's tests of the node tree's lifecycle: insertion, detach, discard, reinsertion, stale ids and `display` toggles.
//!
//! A module of rinch-dom's one integration-test program (`tests/it/main.rs`;
//! `docs/internals/ci.md`, "rinch-dom's test programs"). Each module here was a
//! test program of its own until 2026-12-01, and this area a program of its own
//! until 2026-12-03.

#[cfg(feature = "software-renderer")]
mod contents_blockification_tests;
mod detached_ifc_state_tests;
#[cfg(feature = "software-renderer")]
mod discard_churn_tests;
#[cfg(feature = "software-renderer")]
mod discard_reclaims_tests;
mod display_contents_detach_tests;
mod display_contents_toggle_tests;
mod display_none_ghost_tests;
mod display_none_ifc_root_tests;
mod dom_tests;
#[cfg(feature = "software-renderer")]
mod frozen_box_remeasure_tests;
// Paints with `TinySkiaPainter`, to fill the scrollbar's kept walks.
#[cfg(feature = "software-renderer")]
mod high_water_tests;
mod incremental_matches_fresh_tests;
mod insert_after_in_place_tests;
mod insert_check_tests;
mod keyed_for_order_2129_tests;
mod late_child_reissued_id_1490_tests;
#[cfg(feature = "software-renderer")]
mod move_out_of_document_tests;
mod presence_pair_removal_tests;
mod press_target_tests;
#[cfg(feature = "software-renderer")]
mod reinsertion_handle_tests;
mod stale_layout_history_2144_tests;
#[cfg(feature = "software-renderer")]
mod stale_node_id_tests;
#[cfg(feature = "software-renderer")]
mod stale_side_table_2748_tests;
mod taffy_child_index_tests;
mod taffy_reachability_tests;
mod virtualization_tests;
