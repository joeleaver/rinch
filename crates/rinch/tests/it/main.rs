//! `rinch`'s integration tests: one program, one module per former test file
//! (`docs/internals/ci.md`, "rinch's test programs"). Each file was a
//! program of its own, linking the whole dependency tree again.
//!
//! Tests in one program run on parallel threads of one process, so a module
//! may not assume it is alone in it. In particular nothing here may register
//! the process's main thread (`RinchContext::new` does, and so does
//! `rinch_core::register_main_thread`): the `TestApp`s of this program are
//! host threads of their own (#2778), and `testing_parallel_send_2778` pins the
//! process with no registered main thread. Tests that need one are modules of
//! `tests/main_thread/`, and the tests that need a process of their own are
//! the top-level files, each saying why in its header (`**A program of its
//! own**`).
//!
//! The GPU and live-compositor tests are `#[ignore]`d, and run by name:
//! `cargo test -p rinch --features gpu,video --test it -- --ignored gpu_filter_2719::`.

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

#[cfg(all(feature = "windowing", target_os = "linux"))]
mod activation_token_2501;
#[cfg(all(feature = "testing", feature = "windowing", feature = "components"))]
mod base_styles_off_3194;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
mod bsd_backends_3723;
#[cfg(feature = "clipboard")]
mod clipboard_copy_then;
#[cfg(feature = "windowing")]
mod component_colors_2200;
#[cfg(feature = "windowing")]
mod component_layers_2208;
#[cfg(feature = "windowing")]
mod component_sheet_triggers_3315;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod context_menu_2170;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod context_menu_escape_hook_3442;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod dblclick_3341;
#[cfg(feature = "windowing")]
mod debug_event_latency;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod dropdown_menu_escape_hook_3458;
#[cfg(feature = "windowing")]
mod editor_app_marks_3892;
#[cfg(feature = "windowing")]
mod editor_html_roundtrip;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod editor_tab_focus_3455;
#[cfg(all(target_arch = "wasm32", target_os = "unknown", feature = "embed"))]
mod embed_web_fonts_2102;
#[cfg(all(target_arch = "wasm32", target_os = "unknown", feature = "embed"))]
mod embed_web_images_2100;
#[cfg(feature = "windowing")]
mod filled_contrast_2208;
#[cfg(all(feature = "windowing", target_os = "linux"))]
mod first_frame_scale_2652;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod focus_modality_click_3429;
#[cfg(all(feature = "windowing", target_os = "linux"))]
mod focus_race_2731;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod focus_visible_option_3767;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod focus_visible_script_3440;
#[cfg(feature = "gpu-renderer")]
mod gpu_absolute_escape_2815;
#[cfg(feature = "gpu-renderer")]
mod gpu_backdrop_2719;
#[cfg(feature = "gpu-renderer")]
mod gpu_background_blend_2221;
#[cfg(feature = "gpu-renderer")]
mod gpu_background_tiles_1661;
#[cfg(feature = "gpu-renderer")]
mod gpu_border_dashes_2371;
#[cfg(feature = "gpu-renderer")]
mod gpu_border_edges_2344;
#[cfg(feature = "gpu-renderer")]
mod gpu_box_snap_2368;
#[cfg(feature = "gpu-renderer")]
mod gpu_colr_glyphs_3153;
#[cfg(feature = "gpu-renderer")]
mod gpu_conic_gradient_2719;
#[cfg(feature = "gpu-renderer")]
mod gpu_decoded_rgba_2740;
#[cfg(feature = "gpu-renderer")]
mod gpu_faux_bold_2296;
#[cfg(feature = "gpu-renderer")]
mod gpu_filter_2719;
#[cfg(feature = "gpu-renderer")]
mod gpu_fixed_escape_549;
#[cfg(feature = "gpu-renderer")]
mod gpu_glyph_atlas_2286;
#[cfg(feature = "gpu-renderer")]
mod gpu_gradient_extend_3625;
#[cfg(feature = "gpu-renderer")]
mod gpu_gradient_focal_outside_3748;
#[cfg(feature = "gpu-renderer")]
mod gpu_gradient_hard_stops_3613;
#[cfg(feature = "gpu-renderer")]
mod gpu_gradient_mask_1798;
#[cfg(feature = "gpu-renderer")]
mod gpu_highlight_owner_2666;
#[cfg(feature = "gpu-renderer")]
mod gpu_image_minify_2456;
#[cfg(feature = "gpu-renderer")]
mod gpu_image_rendering_mask_2098;
#[cfg(feature = "gpu-renderer")]
mod gpu_img_content_box_2311;
#[cfg(feature = "gpu-renderer")]
mod gpu_img_placeholder_2309;
#[cfg(feature = "gpu-renderer")]
mod gpu_inline_fragments_2597;
#[cfg(feature = "gpu-renderer")]
mod gpu_paint_decorations_2396;
#[cfg(feature = "gpu-renderer")]
mod gpu_registered_rgba_same_frame_2857;
#[cfg(feature = "gpu-renderer")]
mod gpu_rounded_corners_2321;
#[cfg(feature = "gpu-renderer")]
mod gpu_selected_image_3853;
#[cfg(feature = "gpu-renderer")]
mod gpu_selection_paint_3866;
#[cfg(feature = "gpu-renderer")]
mod gpu_soft_hyphen_2614;
#[cfg(feature = "gpu-renderer")]
mod gpu_subpixel_text_2286;
#[cfg(feature = "gpu-renderer")]
mod gpu_svg_images_2111;
#[cfg(feature = "gpu-renderer")]
mod gpu_text_clip_stroke_2719;
#[cfg(all(feature = "windowing", target_os = "linux"))]
mod hide_show_geometry;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod html_root_viewport_3500_3501;
#[cfg(any(feature = "windowing", feature = "gpu-renderer"))]
mod image_filter_2534;
#[cfg(all(feature = "windowing", target_os = "linux"))]
mod input_region_2741;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod keyboard_context_menu_3342;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod keyboard_scroll_2977;
#[cfg(all(feature = "windowing", target_os = "linux"))]
mod layer_namespace_2821;
#[cfg(all(feature = "windowing", target_os = "linux"))]
mod layer_one_commit_2464;
#[cfg(feature = "windowing")]
mod light_variants_dark_scheme_2879;
mod menu_dom_bar_frame_1032;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod menu_key_hook_rsx_3387;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod menu_keys_3090;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod option_hover_selected_2727;
#[cfg(all(feature = "components", feature = "testing", feature = "windowing"))]
mod popup_press_3996;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod press_targets_3996;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod smooth_scroll_2291;
mod support;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod test_app_children_2793;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod test_app_frame_3200;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod test_app_outputs_2836;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod test_app_svg_styles_3333;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod test_app_window_size_limits_3296;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod testing_harness;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod testing_host_thread_3201;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod testing_parallel_send_2778;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod textarea_field_sizing_typing_3256;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
mod tokio_targets_3395;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod transition_layout_props_3399;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod transition_percentages_2051;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod transition_zero_list_3416;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
mod tray_backends_3716;
#[cfg(feature = "windowing")]
mod tree_row_states_2871;
#[cfg(all(feature = "testing", feature = "windowing"))]
mod ui_clock_2842;

/// Every file under `tests/it/` is reached by a `mod` line: cargo builds
/// only those, so a file without one would silently never run. On the host
/// only: the browser run has no file system.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[test]
fn every_file_is_a_module() {
    rinch_core::test_program::assert_every_file_is_a_module(".", 61);
}

/// Every `gpu_*` module here is named by the release tier's `test-gpu
/// (lavapipe)` job (`.github/workflows/release.yml`). Their tests are
/// `#[ignore]`d, as they need an adapter, and that job runs each module by
/// name, so no other job would notice a module it leaves out: until #3625
/// five were never run anywhere. On the host only, as above.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[test]
fn the_release_tier_runs_every_gpu_module() {
    let root = rinch_core::test_program::manifest_dir();
    let release = std::fs::read_to_string(root.join("../../.github/workflows/release.yml"))
        .expect("the release workflow");
    let modules: Vec<String> = std::fs::read_dir(root.join("tests/it"))
        .expect("tests/it")
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter_map(|f| Some(f.strip_suffix(".rs")?.to_string()))
        .filter(|m| m.starts_with("gpu_"))
        .collect();
    // The positive control: the walk sees the modules (30 on 2026-12-16).
    assert!(
        modules.len() >= 30,
        "only {} gpu_ modules found",
        modules.len()
    );
    // A module counts only on a `run` of this program (`-p rinch ... --test it
    // --`, the line before its `--ignored <module>::`), not in a comment.
    let lines: Vec<&str> = release
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .collect();
    let runs = |m: &str| {
        let filter = format!("--ignored {m}:: ");
        lines.windows(2).any(|w| {
            w[0].starts_with("run ")
                && w[0].contains("-p rinch ")
                && w[0].contains("--test it --")
                && w[1].starts_with(&filter)
        })
    };
    let missing: Vec<&String> = modules.iter().filter(|m| !runs(m)).collect();
    assert!(
        missing.is_empty(),
        "release.yml's test-gpu job runs no `--ignored <module>::` for {missing:?}; \
         add a `run <count> -p rinch --features gpu,video --test it -- --ignored <module>:: \
         --test-threads=1` line"
    );
}

/// The count on each of that job's lines is the number of tests the line
/// runs, so a pull request that adds or removes a GPU test fails here and not
/// in the release tier after it merged. No adapter needed: the program lists
/// its tests, and runs none. `main_thread` and the library's tests make the
/// same check of their own lines. Under the `cfg` of the `gpu_*` modules.
#[cfg(all(feature = "gpu-renderer", target_os = "linux"))]
#[test]
fn the_release_tier_counts_match() {
    rinch_core::test_program::assert_release_tier_counts(
        ".",
        "../../.github/workflows/release.yml",
        "-p rinch --features gpu,video --test it",
    );
}

/// Every GPU test of this program is run by one of the job's lines (#3899).
#[cfg(all(feature = "gpu-renderer", target_os = "linux"))]
#[test]
fn the_release_tier_runs_every_gpu_test() {
    rinch_core::test_program::assert_release_tier_runs_gpu_tests(
        ".",
        "../../.github/workflows/release.yml",
        &["-p rinch --features gpu,video --test it"],
        // It needs an X server as well.
        &["hide_show_geometry::gpu_a_show_after_a_hide_keeps_the_renderer"],
    );
}
