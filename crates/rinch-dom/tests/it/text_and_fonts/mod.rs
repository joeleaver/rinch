//! rinch-dom's tests of fonts, glyph rendering and text decoration and shadows.
//!
//! A module of rinch-dom's one integration-test program (`tests/it/main.rs`;
//! `docs/internals/ci.md`, "rinch-dom's test programs"). Each module here was a
//! test program of its own until 2026-12-01, and this area a program of its own
//! until 2026-12-03.

#[cfg(feature = "software-renderer")]
mod caret_device_scale_tests;
mod caret_primary_font_tests;
#[cfg(feature = "software-renderer")]
mod color_bitmap_glyph_804_tests;
#[cfg(feature = "software-renderer")]
mod colr_glyph_3151_tests;
mod colr_paint_error_3155_tests;
mod emoji_presentation_family_tests;
#[cfg(feature = "software-renderer")]
mod faux_bold_2296_tests;
mod faux_bold_threshold_2343;
#[cfg(feature = "software-renderer")]
mod field_device_lines_tests;
mod font_family_serialization_tests;
#[cfg(feature = "software-renderer")]
mod font_features_3305_paint_tests;
mod font_features_3305_tests;
mod font_metric_units_2422_tests;
mod font_metric_units_opsz_3449_tests;
mod font_optical_sizing_3380_tests;
mod font_size_adjust_chrome_matrix_3833_tests;
mod font_size_adjust_fallbacks_3717_tests;
mod font_size_adjust_searches_3781_tests;
mod font_size_adjust_text_3700_tests;
mod font_sizes_chrome_3860_tests;
mod font_units_chrome_3847_tests;
mod font_weight_normal_tests;
mod font_width_size_adjust_3687_tests;
mod from_font_own_font_3719_tests;
#[cfg(feature = "glyph-atlas")]
mod glyph_atlas_2286_tests;
#[cfg(feature = "glyph-atlas")]
mod glyph_atlas_font_reload_tests;
#[cfg(feature = "software-renderer")]
mod glyph_premultiply_tests;
#[cfg(feature = "software-renderer")]
mod glyph_y_ydown_tests;
#[cfg(feature = "software-renderer")]
mod half_pixel_glyph_blit_tests;
mod inkless_chars_3148_tests;
mod late_font_registration_text_remeasure_tests;
mod media_query_font_units_3710_tests;
mod missing_family_fallback_tests;
mod normal_line_3731_tests;
mod parley_retained_bytes_tests;
#[cfg(feature = "software-renderer")]
mod primary_font_paths_3829_tests;
#[cfg(feature = "software-renderer")]
mod selected_image_3853_tests;
#[cfg(feature = "software-renderer")]
mod selection_edges_3842_tests;
mod selection_gaps_3839_tests;
#[cfg(feature = "software-renderer")]
mod selection_paint_3866_tests;
mod selection_pieces_3826_tests;
#[cfg(feature = "software-renderer")]
mod span_primary_font_3790_tests;
#[cfg(feature = "software-renderer")]
mod spelling_marks_tests;
#[cfg(feature = "software-renderer")]
mod stem_darkening_2286_tests;
#[cfg(feature = "software-renderer")]
mod text_shadow_blur_tests;
#[cfg(feature = "software-renderer")]
mod text_shadow_hidpi_tests;
#[cfg(feature = "software-renderer")]
mod text_shadow_inline_tests;
#[cfg(feature = "software-renderer")]
mod text_shadow_mask_cache_tests;
#[cfg(feature = "software-renderer")]
mod text_shadow_paint_order_tests;
mod text_tests;
mod underline_offset_tests;
mod var_rewrite_family_2870_tests;
#[cfg(feature = "software-renderer")]
mod wavy_decoration_propagation_tests;
mod wavy_underline_tests;
