//! The integration tests of `rinch-rtc`: one program, one module per former
//! test file. Each top-level `tests/*.rs` used to be a program of its own,
//! statically linking the whole dependency tree (webrtc-rs, the codecs).
//! Run one module with `cargo test -p rinch-rtc --test it -- <module>::`
//! (`--features media` for the `media_*` ones).
//!
//! The native tests run in parallel threads of this one process, and the
//! main-thread stand-in (`common`) is process-wide: a test takes its turn
//! with `common::init()` and holds it for its whole body, so the native
//! tests run one at a time. Every peer binds a port of its own
//! (`127.0.0.1:0`). The browser modules (`web_*`) share one page.
//!
//! A file under `tests/it/` that no `mod` line reaches is never compiled;
//! `every_file_is_a_module` below (on the host) fails on one. Three programs
//! stay on their own beside this one, each saying why at its top:
//! `before_app_run.rs`, `media_lifetime.rs` and `review_1993_reneg.rs`.

#[cfg(not(target_arch = "wasm32"))]
mod common;
#[cfg(not(target_arch = "wasm32"))]
mod support;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

#[cfg(not(target_arch = "wasm32"))]
mod exit_closes;
#[cfg(not(target_arch = "wasm32"))]
mod interop_lite;
#[cfg(not(target_arch = "wasm32"))]
mod lifetime;
#[cfg(not(target_arch = "wasm32"))]
mod peer_drop_in_registry_teardown_1952;
#[cfg(not(target_arch = "wasm32"))]
mod review_peer_drop_at_exit;
#[cfg(not(target_arch = "wasm32"))]
mod two_peers;

#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_answerer_section;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_audio_rates;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_bitrate;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_codec_failure;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_codecs;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_dc_latency;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_device_lists;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_drop_at_exit;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_frame_rate;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_levels;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_longrun;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_loopback;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_loss;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_output_device;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_paused_in_on_track;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_reenable;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_rtp_time;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_screen;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_sizes;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_unlabelled_codec;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_view;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_voice_processing;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_vp8_only_offer;
#[cfg(all(not(target_arch = "wasm32"), feature = "media"))]
mod media_wire_loss;

#[cfg(target_arch = "wasm32")]
mod web_channels;
#[cfg(all(target_arch = "wasm32", feature = "media-core"))]
mod web_devices;
#[cfg(target_arch = "wasm32")]
mod web_in_page;
#[cfg(all(target_arch = "wasm32", feature = "media-core"))]
mod web_levels;
#[cfg(target_arch = "wasm32")]
mod web_live_lite;
#[cfg(all(target_arch = "wasm32", feature = "media-core"))]
mod web_media;
#[cfg(all(target_arch = "wasm32", feature = "media-core"))]
mod web_media_native;
#[cfg(all(target_arch = "wasm32", feature = "media-core"))]
mod web_screen;
#[cfg(all(target_arch = "wasm32", feature = "media-core"))]
mod web_voice_processing;

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn every_file_is_a_module() {
    support::program_modules::assert_every_file_is_a_module(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it"),
        35,
    );
}
