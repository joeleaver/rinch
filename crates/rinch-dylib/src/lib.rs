//! Prototype: rinch as one shared Rust `dylib` (see
//! `docs/design/shared-library.md`).
//!
//! An app links to it by naming it once (`use rinch_dylib as _;`) and keeps
//! writing `rinch::…`: rustc then takes `rinch`, and everything `rinch`
//! depends on, from this library instead of linking the rlibs into the
//! executable. Rust has no stable ABI, so every app and this library must
//! come from one compiler and one build of the workspace.

pub use rinch::*;
