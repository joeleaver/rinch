//! Every browser test of `crates/rinch-web/tests/` runs in CI.
//!
//! rinch-web's browser tests are modules of one merged program
//! (`tests/it/main.rs`), but for the few programs of their own beside it that
//! need the top-level document. A file no `mod` line names is compiled by nothing,
//! and a test behind a feature no CI step turns on is compiled by nothing CI
//! runs: its tests do not run, and that looks exactly like passing. This reads
//! the sources the way cargo and rustc find them, and `test-wasm`'s commands
//! (`.github/actions/test-wasm/action.yml`), on the host, where the `test` shards run it.

mod ci_steps;
mod sources;

use std::collections::BTreeSet;
use std::fs;

use ci_steps::{BROWSERS, Features, STEPS_FILE, Step};
use sources::{Program, programs, read, rust_files, tests_dir};

#[test]
fn every_file_is_in_a_program() {
    let tests = tests_dir();
    // Cargo finds the programs by itself. A `[[test]]` section or
    // `autotests = false` would make `programs` wrong.
    let manifest = fs::read_to_string(tests.join("../Cargo.toml")).unwrap();
    for line in manifest.lines().map(str::trim) {
        assert!(
            !line.starts_with("[[test]]") && !line.starts_with("autotests"),
            "rinch-web's test programs are discovered, not listed: `{line}`"
        );
    }

    let mut all = BTreeSet::new();
    rust_files(&tests, &mut all);
    assert!(
        all.len() > 100,
        "positive control: found {} files",
        all.len()
    );
    let mut reached = BTreeSet::new();
    for program in programs(&tests) {
        reached.extend(read(&program).files);
    }
    let lost: Vec<_> = all
        .difference(&reached)
        .map(|p| p.strip_prefix(&tests).unwrap().display().to_string())
        .collect();
    assert!(
        lost.is_empty(),
        "in no test program, so their tests never run (add a `mod` line to \
         tests/it/main.rs or to the area's mod.rs): {lost:?}"
    );
}

/// A merged program's tests are `#[page_test]`s: a plain `#[wasm_bindgen_test]`
/// there would run in the program's own page, which the modules' pages share.
/// Inline modules and `cfg`'d ones are looked into as well.
#[test]
fn a_merged_module_has_no_plain_test() {
    let merged: Vec<Program> = programs(&tests_dir())
        .into_iter()
        .filter(|p| p.merged)
        .collect();
    assert!(!merged.is_empty(), "positive control: no merged program");
    let mut page_tests = 0;
    for program in merged {
        for test in read(&program).tests {
            assert!(
                !test.plain,
                "{}: `{}` must be a `#[page_test]`",
                test.file.display(),
                test.path
            );
            page_tests += 1;
        }
    }
    assert!(
        page_tests > 500,
        "positive control: found {page_tests} page tests"
    );
}

/// A file that is a program by itself costs a wasm-bindgen pass and a browser
/// start in each browser, so it says why it is one.
#[test]
fn a_program_of_its_own_says_why() {
    for program in programs(&tests_dir()).into_iter().filter(|p| !p.merged) {
        assert!(
            fs::read_to_string(&program.root)
                .unwrap()
                .contains("//! **A program of its own**"),
            "{}: make it a module of an area's program, or say why it cannot be \
             (`//! **A program of its own**: …`)",
            program.root.display()
        );
    }
}

fn ci_steps() -> Vec<Step> {
    let tests = tests_dir();
    let manifest = fs::read_to_string(tests.join("../Cargo.toml")).unwrap();
    let ci = fs::read_to_string(tests.join("../../..").join(STEPS_FILE)).unwrap();
    ci_steps::rinch_web_steps(&ci, &Features::from_manifest(&manifest))
}

/// Every test that is not `#[ignore]`d is compiled and run by some `test-wasm`
/// command, in Chrome and in Firefox: the program is one the command runs,
/// its name passes the command's filters, and every `cfg` it sits under holds
/// with the command's features. A test behind `#[cfg(feature = "x")]` that no
/// command builds with `x` is a test that never runs (`rv6_frozen_keys`
/// before #3124, `editor_scroll_into_view`'s collaboration test until then).
#[test]
fn every_test_runs_in_ci_in_both_browsers() {
    let steps = ci_steps();
    let programs = programs(&tests_dir());
    for step in &steps {
        for name in &step.programs {
            assert!(
                programs.iter().any(|p| &p.name == name),
                "{STEPS_FILE}:{}: `--test {name}` names no program",
                step.line
            );
        }
    }
    let mut missing = Vec::new();
    let mut gated = 0;
    // How many tests each step runs, ignored ones aside.
    let mut runs = vec![0usize; steps.len()];
    for program in &programs {
        for test in read(program).tests.iter().filter(|t| !t.ignored) {
            if !test
                .cfg
                .iter()
                .all(|c| ci_steps::holds(c, &BTreeSet::new()))
            {
                gated += 1;
            }
            for browser in BROWSERS {
                let run = steps.iter().any(|step| {
                    step.browser == browser
                        && step.runs(&program.name, &test.path)
                        && test.cfg.iter().all(|c| ci_steps::holds(c, &step.features))
                });
                if !run {
                    missing.push(format!("{browser:?}: {} {}", program.name, test.path));
                }
            }
            for (step, count) in steps.iter().zip(&mut runs) {
                if step.runs(&program.name, &test.path)
                    && test.cfg.iter().all(|c| ci_steps::holds(c, &step.features))
                {
                    *count += 1;
                }
            }
        }
    }
    // A command whose `--test` or filter reaches no test runs nothing, and
    // that reads exactly like a pass.
    for (step, count) in steps.iter().zip(&runs) {
        assert!(
            *count > 0,
            "{STEPS_FILE}:{}: runs no test that is not `#[ignore]`d",
            step.line
        );
    }
    // Positive controls: the commands were read, and some tests are behind a
    // feature, so the `cfg`s were too.
    assert!(steps.len() >= 6, "positive control: {steps:#?}");
    assert!(gated >= 5, "positive control: {gated} feature-gated tests");
    assert!(
        missing.is_empty(),
        "run by no `cargo test -p rinch-web --target wasm32-unknown-unknown` in \
         {STEPS_FILE} (add the program, or a command with the feature its `cfg` \
         needs, to the browser's step): {missing:#?}"
    );
}

/// Every file of this program (`tests/rinch_web_programs/`) is reached by a
/// `mod` line: cargo builds only those, so a check added in a file without one
/// would silently never run.
#[test]
fn every_file_is_a_module() {
    rinch_core::test_program::assert_every_file_is_a_module_in(
        env!("CARGO_MANIFEST_DIR"),
        "tests/rinch_web_programs",
        3,
    );
}
