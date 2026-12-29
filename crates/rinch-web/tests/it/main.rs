//! rinch-web's browser tests: one program (`docs/internals/ci.md`, "One
//! integration-test program per crate" and "rinch-web's test programs").
//!
//! Every module runs in a page of its own, an iframe with a fresh document and
//! a fresh instance of this wasm (`support/page_frame.rs`), so each of its
//! tests is a `#[page_test]`. The areas are modules with their own `mod` lines;
//! the files beside them were programs of their own until 2026-12-03.
//!
//! The files at the top of `tests/` are still programs of their own, each with
//! its reason in its header: they need the top-level document, which no iframe
//! can be.
//!
//! `crates/rinch-web-test-macro/tests/rinch_web_programs` fails on the host for
//! a file under `tests/` that no `mod` line reaches, for a plain
//! `#[wasm_bindgen_test]` here, and for a test no `test-wasm` command runs in
//! Chrome and in Firefox (`.github/actions/test-wasm/action.yml`).
#![cfg(target_arch = "wasm32")]

wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

mod support;
use support::{clipboard, engine, page_frame};

mod components;
mod document;
mod editor;
mod editor_caret;
mod focus;
mod pointer;

mod drag_auto_scroll;
mod editor_read_only;
mod editor_word_dictionary;
#[cfg(feature = "web-gpu")]
mod render_surface_gpu_1768;
#[cfg(feature = "web-gpu")]
mod render_surface_gpu_lost_1768;
#[cfg(feature = "web-gpu")]
mod render_surface_gpu_lost_again_3886;
mod review2_1592;
mod review_1449_caret_point;
#[cfg(feature = "collaboration")]
mod rv6_frozen_keys;
#[cfg(feature = "surface-worker")]
mod surface_worker_3894;
