//! **A program of its own**: it checks the panic of a program that never
//! invokes `rinch_core::install_log_capture!`, which the `it` program does.
//!
//! A test binary that uses `capture_events` but forgot
//! `rinch_core::install_log_capture!` fails at once, naming the macro, rather
//! than installing lazily and racing other threads' first registration of a
//! callsite (`rinch_core::log_capture`'s docs). Own binary: the install is per
//! process, and every other binary that captures has it.

use rinch_core::log_capture::capture_events;
use tracing::Level;

#[test]
#[should_panic(expected = "needs `rinch_core::install_log_capture!();` once in this test binary")]
fn capturing_without_the_install_macro_panics_and_names_it() {
    let _ = capture_events(Level::TRACE, || tracing::warn!("never seen"));
}
