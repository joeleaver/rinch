//! The integration tests of `rinch-ws`: one program, one module per former
//! test file. Each top-level `tests/*.rs` used to be a program of its own,
//! statically linking the whole dependency tree. Run one module with
//! `cargo test -p rinch-ws --test it -- <module>::`; the browser module with
//! `--target wasm32-unknown-unknown` (`landing.yml`'s `test-wasm` job).
//!
//! The tests run in parallel threads of this one process: a module may not
//! assume it is alone in it. The runtime stand-in (`common`) is process-wide,
//! so a test that pumps the main-thread queue holds its turn (`common::init`)
//! for its whole body. A file under `tests/it/` that no `mod` line reaches is
//! never compiled; `every_file_is_a_module` below (on the host) fails on one.

#[cfg(not(target_arch = "wasm32"))]
mod common;
#[cfg(not(target_arch = "wasm32"))]
mod support;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

#[cfg(not(target_arch = "wasm32"))]
mod close;
#[cfg(not(target_arch = "wasm32"))]
mod connect_failure_close;
#[cfg(not(target_arch = "wasm32"))]
mod drop_at_exit_1952;
#[cfg(not(target_arch = "wasm32"))]
mod echo;
#[cfg(not(target_arch = "wasm32"))]
mod review_drop_unregisters_1983;
#[cfg(not(target_arch = "wasm32"))]
mod review_reentrant_1983;
#[cfg(not(target_arch = "wasm32"))]
mod stream_1767;
#[cfg(not(target_arch = "wasm32"))]
mod subprotocols_1773;
#[cfg(not(target_arch = "wasm32"))]
mod tls;
#[cfg(target_arch = "wasm32")]
mod web_subprotocols_1773;

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn every_file_is_a_module() {
    support::program_modules::assert_every_file_is_a_module(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it"),
        14,
    );
}
