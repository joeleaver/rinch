//! Visual regression testing for rinch.
//!
//! Compares rinch GPU rendering against browser (Chromium) rendering
//! of equivalent HTML/CSS.

pub mod browser;
pub mod capture;
pub mod compare;
pub mod css_export;
#[cfg(feature = "html-compare")]
pub mod html_compare;
pub mod html_serializer;
pub mod report;
pub mod runner;

/// This crate's folder: its scripts, scenarios and baselines are read there.
///
/// Asked at run time, never `env!("CARGO_MANIFEST_DIR")`, which would write the
/// checkout's path into the program and keep a compiler cache from sharing it:
/// what `cargo run` and `cargo test` set, else the crate's folder under the
/// repository root the program was started in, else the working directory.
pub fn crate_root() -> std::path::PathBuf {
    if let Some(dir) = std::env::var_os("CARGO_MANIFEST_DIR") {
        return dir.into();
    }
    let from_root = std::path::PathBuf::from("crates/rinch-visual-test");
    let folder = if from_root.is_dir() {
        from_root
    } else {
        ".".into()
    };
    std::path::absolute(&folder).unwrap_or(folder)
}

pub use compare::ComparisonResult;
pub use css_export::computed_style_to_css;
pub use html_serializer::{HtmlConfig, serialize_to_html};
pub use runner::{TestDefinition, TestResult, TestRunner};
