//! rinch-dom's tests of line breaking and white space: break opportunities, NBSP, soft hyphens, `<wbr>`, justification and spacing.
//!
//! A module of rinch-dom's one integration-test program (`tests/it/main.rs`;
//! `docs/internals/ci.md`, "rinch-dom's test programs"). Each module here was a
//! test program of its own until 2026-12-01, and this area a program of its own
//! until 2026-12-03.

mod atomic_inline_soft_wrap_1238_differential;
mod atomic_inline_soft_wrap_1238_tests;
mod break_word_min_content_2363_tests;
#[cfg(feature = "software-renderer")]
mod justify_hanging_spaces_1056_tests;
mod letter_word_spacing_tests;
#[cfg(feature = "software-renderer")]
mod ligature_break_2381_tests;
#[cfg(feature = "software-renderer")]
mod line_separator_inline_tests;
#[cfg(feature = "software-renderer")]
mod nbsp_glue_line_break_tests;
#[cfg(feature = "software-renderer")]
mod nbsp_glue_oracle_tests;
#[cfg(feature = "software-renderer")]
mod nbsp_glue_property_tests;
#[cfg(feature = "software-renderer")]
mod nbsp_line_box_review_tests;
#[cfg(feature = "software-renderer")]
mod nbsp_line_box_tests;
mod nowrap_root_wrapping_descendant_tests;
#[cfg(feature = "software-renderer")]
mod nowrap_seam_breaks_tests;
#[cfg(feature = "software-renderer")]
mod overflowing_box_line_end_1081_tests;
#[cfg(feature = "software-renderer")]
mod per_element_white_space_tests;
mod percent_letter_word_spacing_tests;
mod pre_space_seams_1243_differential;
mod pre_space_seams_1243_tests;
#[cfg(feature = "software-renderer")]
mod soft_hyphen_2614_tests;
#[cfg(feature = "software-renderer")]
mod soft_hyphen_2654_tests;
#[cfg(feature = "software-renderer")]
mod soft_hyphen_seams_2604_tests;
#[cfg(feature = "software-renderer")]
mod tab_stop_1122_tests;
mod tab_stop_font_settings_3381_tests;
mod text_align_trailing_spaces_1042_tests;
#[cfg(feature = "software-renderer")]
mod text_leaf_white_space_1279_tests;
#[cfg(feature = "software-renderer")]
mod trailing_forced_break_tests;
#[cfg(feature = "software-renderer")]
mod url_line_break_2369_tests;
mod wbr_empty_line_2944_tests;
mod wbr_white_space_2944_differential;
#[cfg(feature = "software-renderer")]
mod white_space_break_spaces_1043_tests;
#[cfg(feature = "software-renderer")]
mod word_break_line_break_2388_tests;
#[cfg(feature = "software-renderer")]
mod zero_width_line_break_2382_tests;
