//! rinch-dom's tests of bidirectional text, caret and selection geometry, and the text and box geometry queries.
//!
//! A module of rinch-dom's one integration-test program (`tests/it/main.rs`;
//! `docs/internals/ci.md`, "rinch-dom's test programs"). Each module here was a
//! test program of its own until 2026-12-01, and this area a program of its own
//! until 2026-12-03.

mod bidi_base_and_unicode_bidi_tests;
mod bounding_rect_1779_tests;
mod caret_beside_boxes_tests;
mod dir_attribute_2272_tests;
mod explicit_direction_paragraphs_2962_tests;
mod geometry_queries_2257_tests;
mod inline_box_bidi_2542_tests;
#[cfg(feature = "software-renderer")]
mod inline_fragments_2597_tests;
mod inline_geom_2616_tests;
#[cfg(feature = "software-renderer")]
mod justified_caret_runs_1594_1682_tests;
mod justify_direction_1995_tests;
mod layout_box_in_tests;
mod line_edge_caret_2950_tests;
mod plaintext_paragraphs_2940_tests;
mod selection_rect_line_box_tests;
mod selection_rects_bidi_1114_tests;
mod selection_rects_boxes_1120_tests;
#[cfg(feature = "software-renderer")]
mod text_line_walk_1066_tests;
mod text_over_children_1487_tests;
#[cfg(feature = "software-renderer")]
mod text_query_boxes_2575_tests;

// Support that more than one module here uses, declared once: one file
// loaded as two modules of a program is clippy's `duplicate_mod`.
#[path = "../../support/inline_geom_2616.rs"]
mod inline_geom_2616;
