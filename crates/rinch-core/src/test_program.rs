//! The check a crate's one integration-test program (`tests/it/main.rs`) runs
//! on itself (`test-util`).
//!
//! Cargo builds only the files a program's `mod` lines reach, so a file added
//! under `tests/it/` without one would never be compiled and its tests would
//! silently not run. [`assert_every_file_is_a_module`] fails a test instead.
//! The convention it guards (one program per crate, the exceptions that stay
//! programs of their own) is `docs/internals/ci.md`, "One integration-test
//! program per crate".
//!
//! [`assert_release_tier_counts`] is a second check a test program makes of
//! itself: the release tier states how many of its GPU tests each command runs.
//! [`assert_release_tier_runs_gpu_tests`] is a third: some command runs each.

mod release_tier;

pub use release_tier::{assert_release_tier_counts, assert_release_tier_runs_gpu_tests};

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The directory of the package whose test is running.
///
/// Asked at run time, of the `CARGO_MANIFEST_DIR` that `cargo test`, `cargo
/// nextest` and `cargo run` set for the process, else the working directory,
/// which is the package's for a test cargo runs: a binary started by hand is
/// to be started there, from a shell without the variable (one that inherited
/// another package's reads that package).
///
/// Never `env!("CARGO_MANIFEST_DIR")` instead. That writes the checkout's path
/// into the program, so a compiler cache cannot share it between worktrees,
/// and a shared target directory can hand a test the binary a since-deleted
/// worktree built, which then looks there (#275). CI refuses it
/// (`.github/scripts/changed_crates.py`).
///
/// # Panics
///
/// With neither the variable nor a working directory.
pub fn manifest_dir() -> PathBuf {
    std::env::var_os("CARGO_MANIFEST_DIR").map_or_else(
        || std::env::current_dir().expect("a working directory"),
        PathBuf::from,
    )
}

/// Every `.rs` file under `<manifest_dir>/tests/it`, in every subdirectory, is
/// reached by a `mod` line, and every `mod` line names a file that exists.
///
/// A directory's module root is its `main.rs` (the program), its `mod.rs`, or
/// the sibling `<dir>.rs`; the `mod` lines are read from that file. A `mod`
/// line under a `#[path]` attribute names a file elsewhere and is not counted;
/// one under a `#[cfg]` attribute (on its own line or the same one) is.
/// Inline modules (`mod name { … }`) are part of their file and not counted.
/// A directory holding no `.rs` file (fixtures) is not a module.
///
/// `manifest_dir` is used only when the test process has no
/// `CARGO_MANIFEST_DIR`, which `cargo test` and `cargo nextest` set (see
/// [`manifest_dir`]). Pass `"."`, the package's directory being the one cargo
/// runs a test in; never `env!("CARGO_MANIFEST_DIR")`.
///
/// `at_least` is the positive control: the walk must see that many `.rs`
/// files, so an empty or wrong directory cannot pass.
///
/// # Panics
///
/// On any file no `mod` line reaches, any `mod` line without its file, or a
/// walk that saw fewer than `at_least` files.
pub fn assert_every_file_is_a_module(manifest_dir: &str, at_least: usize) {
    assert_every_file_is_a_module_in(manifest_dir, "tests/it", at_least);
}

/// [`assert_every_file_is_a_module`] for a test program in another directory
/// than `tests/it`: `program` is its directory relative to the manifest
/// directory, the one holding its `main.rs` (`"tests/main_thread"`).
///
/// # Panics
///
/// As [`assert_every_file_is_a_module`].
pub fn assert_every_file_is_a_module_in(manifest_dir: &str, program: &str, at_least: usize) {
    let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(manifest_dir));
    assert_program(&manifest_dir.join(program), at_least);
}

/// The assertion both entry points make, on the program directory itself.
fn assert_program(program: &Path, at_least: usize) {
    let report = check_program(program);
    assert!(
        report.files >= at_least,
        "found only {} `.rs` files under {}, expected at least {at_least}",
        report.files,
        program.display()
    );
    assert!(
        report.problems.is_empty(),
        "the test program under {} does not compile every file:\n{}",
        program.display(),
        report.problems.join("\n")
    );
}

/// What [`check_program`] found.
#[derive(Debug, Default)]
struct Report {
    /// `.rs` files seen, the program's `main.rs` included.
    files: usize,
    /// One line per file no `mod` line reaches, or `mod` line with no file.
    problems: Vec<String>,
}

fn check_program(dir: &Path) -> Report {
    let mut report = Report::default();
    let main = dir.join("main.rs");
    if main.is_file() {
        report.files += 1;
        check_module(dir, &main, &mut report);
    } else {
        report
            .problems
            .push(format!("{} is missing", main.display()));
    }
    report
}

/// Check the children of the module whose source is `root` and whose child
/// files live in `dir`, then recurse into each child that has children.
fn check_module(dir: &Path, root: &Path, report: &mut Report) {
    let src = match std::fs::read_to_string(root) {
        Ok(src) => src,
        Err(e) => {
            report.problems.push(format!("{}: {e}", root.display()));
            return;
        }
    };
    let declared = declared_modules(&src);
    let root_name = root.file_name();

    // The children on disk: `<name>.rs` files (not the root itself) and
    // directories holding any `.rs` file. A file's module name is its stem; a
    // directory's is its whole name, so a `v1.2/` is never taken for `v1` (and
    // its files for that module's, #3408).
    let mut on_disk = BTreeSet::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for path in entries.flatten().map(|e| e.path()) {
            if path.is_dir() {
                if holds_rust(&path)
                    && let Some(name) = path.file_name()
                {
                    on_disk.insert(name.to_string_lossy().into_owned());
                }
            } else if path.extension().is_some_and(|x| x == "rs")
                && path.file_name() != root_name
                && let Some(stem) = path.file_stem()
            {
                report.files += 1;
                on_disk.insert(stem.to_string_lossy().into_owned());
            }
        }
    }

    for name in on_disk.difference(&declared) {
        report.problems.push(format!(
            "no `mod {name};` in {} reaches {}",
            root.display(),
            dir.join(name).display()
        ));
    }
    for name in declared.difference(&on_disk) {
        report.problems.push(format!(
            "{} declares `mod {name};`, which has no file in {}",
            root.display(),
            dir.display()
        ));
    }

    for name in declared.intersection(&on_disk) {
        let child_dir = dir.join(name);
        if !child_dir.is_dir() {
            continue;
        }
        let file = dir.join(format!("{name}.rs"));
        let child_root = if file.is_file() {
            file
        } else {
            let mod_rs = child_dir.join("mod.rs");
            if !mod_rs.is_file() {
                report.problems.push(format!(
                    "{} has neither a `mod.rs` nor a sibling `{name}.rs`",
                    child_dir.display()
                ));
                continue;
            }
            report.files += 1;
            mod_rs
        };
        check_module(&child_dir, &child_root, report);
    }
}

/// Whether `dir` or any directory under it holds a `.rs` file.
fn holds_rust(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().map(|e| e.path()).any(|p| {
            if p.is_dir() {
                holds_rust(&p)
            } else {
                p.extension().is_some_and(|x| x == "rs")
            }
        })
    })
}

/// The names of the file modules `src` declares (`mod name;`, with any
/// visibility and any attributes before it), minus those under `#[path]`.
fn declared_modules(src: &str) -> BTreeSet<String> {
    let mut declared = BTreeSet::new();
    let mut under_path = false;
    for line in src.lines() {
        let mut rest = line.trim();
        let mut path_attr = under_path;
        // Attributes on the same line, `#[cfg(test)] mod name;`.
        while rest.starts_with("#[") {
            let Some(end) = rest.find(']') else { break };
            path_attr |= rest.starts_with("#[path");
            rest = rest[end + 1..].trim_start();
        }
        if rest.is_empty() && line.trim().starts_with("#[") {
            // An attribute line: it applies to the next item.
            under_path = path_attr;
            continue;
        }
        if let Some(name) = mod_declaration(rest)
            && !path_attr
        {
            declared.insert(name.to_owned());
        }
        under_path = false;
    }
    declared
}

/// `name` if `item` is `[pub[(…)]] mod name;`.
fn mod_declaration(item: &str) -> Option<&str> {
    let item = match item.strip_prefix("pub") {
        Some(rest) if rest.starts_with('(') => rest[rest.find(')')? + 1..].trim_start(),
        Some(rest) if rest.starts_with(' ') => rest.trim_start(),
        _ => item,
    };
    let name = item.strip_prefix("mod ")?.strip_suffix(';')?.trim();
    (!name.is_empty() && name.chars().all(|c| c == '_' || c.is_alphanumeric())).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch tree under the target dir's temp space, removed on drop.
    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let root = std::env::temp_dir()
                .join(format!("rinch-test-program-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            for (path, src) in files {
                let path = root.join(path);
                // ci-reads: not a read (the scratch tree under the temp dir, not the package's).
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, src).unwrap();
            }
            Self(root)
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn declarations_are_read_with_visibility_and_attributes() {
        let src = "mod a;\npub mod b;\npub(crate) mod c;\n#[cfg(feature = \"x\")]\nmod d;\n\
                   #[cfg(test)] mod e;\n#[path = \"../x.rs\"]\nmod f;\n#[path = \"y.rs\"] mod g;\n\
                   mod inline {\n}\n// mod h;\nmodule;\n";
        let got: Vec<_> = declared_modules(src).into_iter().collect();
        assert_eq!(got, ["a", "b", "c", "d", "e"]);
    }

    #[test]
    fn a_complete_tree_passes_and_counts_every_file() {
        let tree = Tree::new(
            "complete",
            &[
                ("main.rs", "mod a;\nmod area;\nmod sib;\n"),
                ("a.rs", ""),
                ("area/mod.rs", "mod inner;\n"),
                ("area/inner.rs", ""),
                ("sib.rs", "mod leaf;\n"),
                ("sib/leaf.rs", ""),
                ("fixtures/data.txt", ""),
            ],
        );
        let report = check_program(&tree.0);
        assert!(report.problems.is_empty(), "{:?}", report.problems);
        assert_eq!(report.files, 6);
    }

    #[test]
    fn an_unreached_file_fails_at_any_depth() {
        let tree = Tree::new(
            "unreached",
            &[
                ("main.rs", "mod area;\n"),
                ("stray.rs", ""),
                ("area/mod.rs", ""),
                ("area/deep_stray.rs", ""),
                ("orphan_dir/x.rs", ""),
            ],
        );
        let report = check_program(&tree.0);
        assert_eq!(report.problems.len(), 3, "{:?}", report.problems);
        for name in ["stray", "deep_stray", "orphan_dir"] {
            assert!(
                report.problems.iter().any(|p| p.contains(name)),
                "{name} reported: {:?}",
                report.problems
            );
        }
    }

    /// A directory's module name is its whole name: `v1.2/` is not module
    /// `v1`, so the file in it is reported, not hidden behind `v1.rs` (#3408).
    #[test]
    fn a_directory_named_with_a_dot_is_not_its_stem() {
        let tree = Tree::new(
            "dotted-dir",
            &[("main.rs", "mod v1;\n"), ("v1.rs", ""), ("v1.2/x.rs", "")],
        );
        let report = check_program(&tree.0);
        assert_eq!(report.problems.len(), 1, "{:?}", report.problems);
        assert!(report.problems[0].contains("v1.2"), "{:?}", report.problems);
    }

    #[test]
    fn a_mod_line_without_its_file_fails() {
        let tree = Tree::new("missing", &[("main.rs", "mod gone;\n")]);
        let report = check_program(&tree.0);
        assert_eq!(report.problems.len(), 1, "{:?}", report.problems);
        assert!(report.problems[0].contains("gone"));
    }

    #[test]
    fn a_missing_program_fails() {
        let tree = Tree::new("empty", &[("other.rs", "")]);
        let report = check_program(&tree.0);
        assert!(
            report.problems[0].contains("main.rs"),
            "{:?}",
            report.problems
        );
    }

    /// The panic message of `assert_program(dir, at_least)`, or `None` if it
    /// passed.
    fn assert_program_panic(dir: &Path, at_least: usize) -> Option<String> {
        let result = std::panic::catch_unwind(|| assert_program(dir, at_least));
        result.err().map(|payload| {
            payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                .unwrap_or_default()
        })
    }

    /// What every crate's guard calls fails on an orphan file and passes once
    /// the orphan is gone: the same tree, with and without it.
    #[test]
    fn the_assertion_fails_on_an_orphan_and_passes_without_it() {
        let files = [
            ("main.rs", "mod support;\nmod area;\n"),
            ("support/mod.rs", "pub mod helper;\n"),
            ("support/helper.rs", ""),
            ("area.rs", ""),
            ("fixtures/data.txt", ""),
        ];
        let tree = Tree::new("assert-orphan", &files);
        assert_eq!(assert_program_panic(&tree.0, 4), None);

        // ci-reads: not a read (the scratch tree under the temp dir, not the package's).
        std::fs::write(tree.0.join("forgotten.rs"), "#[test] fn never_runs() {}").unwrap();
        let message = assert_program_panic(&tree.0, 4).expect("an orphan at the top fails");
        assert!(message.contains("forgotten"), "{message}");

        std::fs::remove_file(tree.0.join("forgotten.rs")).unwrap();
        // ci-reads: not a read (the scratch tree under the temp dir, not the package's).
        std::fs::write(tree.0.join("support/stray.rs"), "").unwrap();
        let message = assert_program_panic(&tree.0, 4).expect("an orphan in a module fails");
        assert!(message.contains("stray"), "{message}");

        std::fs::remove_file(tree.0.join("support/stray.rs")).unwrap();
        assert_eq!(assert_program_panic(&tree.0, 4), None);
    }

    /// The positive control: a tree with fewer files than `at_least` fails,
    /// even with nothing orphaned.
    #[test]
    fn the_assertion_fails_below_its_positive_control() {
        let tree = Tree::new("assert-few", &[("main.rs", "mod a;\n"), ("a.rs", "")]);
        assert_eq!(assert_program_panic(&tree.0, 2), None);
        let message = assert_program_panic(&tree.0, 3).expect("too few files fails");
        assert!(message.contains("found only 2"), "{message}");
    }

    /// `assert_every_file_is_a_module_in` walks the directory it names under
    /// the manifest directory: this crate's own `tests/it` passes through it.
    #[test]
    fn a_named_program_directory_is_walked() {
        assert_every_file_is_a_module_in(".", "tests/it", 2);
        let missing = std::panic::catch_unwind(|| {
            assert_every_file_is_a_module_in(".", "tests/no_such_program", 0)
        });
        assert!(
            missing.is_err(),
            "a program directory with no main.rs fails"
        );
    }
}
