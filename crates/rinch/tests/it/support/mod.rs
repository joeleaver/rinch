//! Helpers shared by several modules of this program.

#[cfg(feature = "windowing")]
pub mod component_paint_2208;
/// The Chrome references of the #2719 filter cases, shared with
/// `rinch-dom`'s own tests.
#[cfg(feature = "gpu-renderer")]
#[path = "../../../../rinch-dom/tests/support/filter_2719_chrome.rs"]
pub mod filter_2719_chrome;
#[cfg(all(feature = "windowing", target_os = "linux"))]
pub mod layer_probe;
#[cfg(feature = "gpu-renderer")]
pub mod vello_pixels;
