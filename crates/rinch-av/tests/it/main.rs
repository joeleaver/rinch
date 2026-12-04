//! The integration tests of `rinch-av`: one program, one module per former
//! test file. Each top-level `tests/*.rs` used to be a program of its own.
//! They are browser tests (`--features audio,camera --target
//! wasm32-unknown-unknown`, `landing.yml`'s `test-wasm` job): one module runs
//! with `cargo test -p rinch-av --features audio,camera --target
//! wasm32-unknown-unknown --test it -- <module>::`.
//!
//! The modules share one page: a module may not assume it is the first to
//! open an `AudioContext`, a track or a `<video>` in it. A file under
//! `tests/it/` that no `mod` line reaches is never compiled;
//! `every_file_is_a_module` below (on the host) fails on one. The fixtures
//! stay in `tests/fixtures/`.

#[cfg(not(target_arch = "wasm32"))]
mod support;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

#[cfg(target_arch = "wasm32")]
mod dsp_web;
#[cfg(target_arch = "wasm32")]
mod web_capture;
#[cfg(target_arch = "wasm32")]
mod web_capture_lifetimes;

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn every_file_is_a_module() {
    support::program_modules::assert_every_file_is_a_module(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it"),
        6,
    );
}
