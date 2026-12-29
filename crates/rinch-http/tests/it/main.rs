//! The integration tests of `rinch-http`: one program, one module per former
//! test file. Each top-level `tests/*.rs` used to be a program of its own,
//! statically linking the whole dependency tree. Run one module with
//! `cargo test -p rinch-http --test it -- <module>::`.
//!
//! The tests run in parallel threads of this one process: a module may not
//! assume it is alone in it. The runtime stand-in (`support::main_thread`)
//! makes each test thread a host of its own, which drains only its own
//! callbacks, so the tests that pump it run beside each other. A
//! file under `tests/it/` that no `mod` line reaches is never compiled;
//! `every_file_is_a_module` below fails on one.
#![cfg(not(target_arch = "wasm32"))]

mod support;

mod delete_body_3942;
mod fetch_async_1767;
mod limits_3937;
mod native_roundtrip;
mod redirect_location_3941;
mod stream_3896;

#[test]
fn every_file_is_a_module() {
    rinch_core::test_program::assert_every_file_is_a_module(env!("CARGO_MANIFEST_DIR"), 10);
}
