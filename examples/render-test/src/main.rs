//! Headless renderer test fixture.
//!
//! Renders individual rinch components to PNG files without opening a window.
//! Compile without `gpu` feature for software rendering (tiny-skia),
//! or with `gpu` feature for GPU rendering (vello).
//!
//! Usage:
//!   cargo run -p render-test                    # software renderer
//!   cargo run -p render-test -- --output /tmp   # custom output dir
//!   cargo run -p render-test -- --list          # list available tests
//!   cargo run -p render-test -- button badge    # render specific tests

mod cases;
mod html_dump;
mod render;

use rinch::prelude::*;
use std::path::PathBuf;

use cases::{TestCase, test_cases};
use html_dump::dump_html_baselines;
use render::render_to_png;

// ── Main ─────────────────────────────────────────────────────────────────────

fn renderer_name() -> &'static str {
    if cfg!(feature = "gpu") {
        "gpu"
    } else {
        "software"
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();

    // Parse --output dir
    let default_output = format!("renderer-compare/{}", renderer_name());
    let mut output_dir = PathBuf::from(&default_output);
    let mut filter: Vec<&str> = Vec::new();
    let mut list_mode = false;
    let mut dump_css = false;
    let mut dump_html = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--output" | "-o" => {
                i += 1;
                if i < args.len() {
                    output_dir = PathBuf::from(&args[i]);
                }
            }
            "--list" | "-l" => {
                list_mode = true;
            }
            "--dump-css" => {
                dump_css = true;
            }
            "--dump-html" => {
                dump_html = true;
            }
            arg => {
                filter.push(arg);
            }
        }
        i += 1;
    }

    let tests = test_cases();

    if list_mode {
        for t in &tests {
            println!("  {} ({}x{})", t.name, t.width, t.height);
        }
        println!("\n{} tests total", tests.len());
        return;
    }

    if dump_css {
        // Dump the full CSS (theme + components) to stdout
        rinch::update_theme(&ThemeProviderProps::default());
        if let Some(css) = rinch_core::get_current_theme_css() {
            print!("{}", css);
        }
        return;
    }

    // Initialize theme CSS before rendering any components
    rinch::update_theme(&ThemeProviderProps::default());

    if dump_html {
        dump_html_baselines(&tests, &filter, &output_dir);
        return;
    }

    std::fs::create_dir_all(&output_dir).expect("create output dir");

    let tests_to_run: Vec<&TestCase> = if filter.is_empty() {
        tests.iter().collect()
    } else {
        tests
            .iter()
            .filter(|t| filter.iter().any(|f| t.name.contains(f)))
            .collect()
    };

    println!(
        "Rendering {} test(s) via {} to {}",
        tests_to_run.len(),
        renderer_name(),
        output_dir.display()
    );

    for test in &tests_to_run {
        let png = render_to_png(test.component, test.width, test.height);
        let path = output_dir.join(format!("{}.png", test.name));
        std::fs::write(&path, &png).expect("write PNG");
        println!(
            "  {} ({}x{}) -> {} bytes",
            test.name,
            test.width,
            test.height,
            png.len()
        );
    }

    println!("Done!");
}
