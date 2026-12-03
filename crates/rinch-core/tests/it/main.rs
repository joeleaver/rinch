//! rinch-core's integration tests: one program, one module per area
//! (`docs/internals/ci.md`, "One integration-test program per crate").
//!
//! The top-level files beside `tests/it/` are programs of their own, each with
//! its reason in its header: they register the process's main thread, install
//! the cross-thread dispatcher, or need no task scheduler installed, all of it
//! process-wide and unchangeable once set. Nothing in this program registers a
//! main thread or a dispatcher. The tests here that use the process-wide
//! main-thread queue take it in turn (`support::main_queue`).

// `capture_events` needs its subscriber set before `main`, once per program
// (`send_to_non_host_signal_2889`).
rinch_core::install_log_capture!();

mod support;

mod app_callback_untracked_931;
mod callback_invoke_untracked_285;
mod dispatch_main_callback_no_dispatcher;
mod effect_own_reads_3047;
mod host_threads_2778;
mod main_queue_context_root;
mod main_queue_document;
mod main_queue_drop_reentry;
mod raw_minted_nodes_732;
mod review_1527_scope_tls;
mod review_1542_stray_queue;
mod send_to_non_host_signal_2889;
mod stale_handle_wrap_2780;
mod task_1767;

/// Every file under `tests/it/` is reached by a `mod` line: cargo would skip
/// one that is not, without a word.
#[test]
fn every_file_is_a_module() {
    rinch_core::test_program::assert_every_file_is_a_module(env!("CARGO_MANIFEST_DIR"), 17);
}
