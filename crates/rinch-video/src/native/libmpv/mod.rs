//! libmpv, loaded at run time (issue #3116).
//!
//! - `ffi`: the C types and the table of every function used.
//! - `search`: the names libmpv goes by and where they may be found.
//! - `loader`: opening a library, checking it, and keeping it.
//! - `handle`: a safe wrapper over one mpv core.
//! - `render`: the software render context.
//!
//! Nothing here links libmpv: a program using this crate starts without it.

pub(crate) mod ffi;
pub(crate) mod handle;
pub(crate) mod loader;
pub(crate) mod render;
mod search;

#[cfg(test)]
mod loader_tests;
