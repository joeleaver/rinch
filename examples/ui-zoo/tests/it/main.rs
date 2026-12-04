//! The integration tests of `ui-zoo`: one program, one module per former test
//! file. Each top-level `tests/*.rs` used to be a program of its own,
//! statically linking the whole dependency tree. Run one module with
//! `cargo test -p ui-zoo --test it -- <module>::`.
//!
//! Every test takes its turn at the main-thread stand-in
//! (`support::main_thread`), which also denies every device open, and holds
//! it for its whole body: the tests run one at a time. A file under
//! `tests/it/` that no `mod` line reaches is never compiled;
//! `every_file_is_a_module` below fails on one.
#![cfg(not(target_arch = "wasm32"))]

mod support;

mod av_opens_no_device;
mod webrtc_in_page;
mod webrtc_swap_failure;

#[test]
fn every_file_is_a_module() {
    support::program_modules::assert_every_file_is_a_module(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it"),
        7,
    );
}
