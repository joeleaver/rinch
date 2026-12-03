//! rinch-dom's tests of the fixtures and probes written during reviews of layout and paint fixes.
//!
//! A module of rinch-dom's one integration-test program (`tests/it/main.rs`;
//! `docs/internals/ci.md`, "rinch-dom's test programs"). Each module here was a
//! test program of its own until 2026-12-01, and this area a program of its own
//! until 2026-12-03.

mod review2_1409_tests;
mod review2_1434_tests;
mod review2_1488_fixtures;
mod review2_1510_1010_fixtures;
#[cfg(feature = "software-renderer")]
mod review2_1673_fixtures;
mod review2_2213_layout_tests;
mod review_1333_real_repro;
mod review_1477_fixtures;
mod review_1488_fixtures;
mod review_1494_fixtures;
mod review_1510_1010_fixtures;
#[cfg(feature = "software-renderer")]
mod review_1587_tests;
mod review_1669_fixtures;
mod review_1670_query_frame_tests;
#[cfg(feature = "software-renderer")]
mod review_1671_tests;
#[cfg(feature = "software-renderer")]
mod review_1673_fixtures;
#[cfg(feature = "software-renderer")]
mod review_1699_probes;
mod review_1713_fixtures;
#[cfg(feature = "software-renderer")]
mod review_1744_probe_tests;
#[cfg(feature = "software-renderer")]
mod review_1754_fixtures;
