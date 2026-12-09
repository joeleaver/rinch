//! Code more than one module of the program uses, and the locks that keep
//! modules apart where they touch the same process-wide state.
//!
//! Support files that other crates' tests include too (`crates/rinch`'s GPU
//! twins, `crates/rinch-web`'s browser twins) stay in `tests/support/` and are
//! declared, once, by the module that uses them.

pub mod child;
pub mod gated_loader;
pub mod locks;
pub mod perf_expect;
pub mod program_modules;
pub mod style_twin;
#[cfg(feature = "software-renderer")]
pub mod text_residency;
