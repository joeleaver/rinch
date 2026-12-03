//! The check a crate's one integration-test program (`tests/it/main.rs`) runs
//! on itself (`test-util`).
//!
//! Cargo builds only the files a program's `mod` lines reach, so a file added
//! under `tests/it/` without one would never be compiled and its tests would
//! silently not run. [`assert_every_file_is_a_module`] fails a test instead.
//! The convention it guards (one program per crate, the exceptions that stay
//! programs of their own) is `docs/internals/ci.md`, "One integration-test
//! program per crate".

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Every `.rs` file under `<manifest_dir>/tests/it`, in every subdirectory, is
/// reached by a `mod` line, and every `mod` line names a file that exists.
///
/// A directory's module root is its `main.rs` (the program), its `mod.rs`, or
/// the sibling `<dir>.rs`; the `mod` lines are read from that file. A `mod`
/// line under a `#[path]` attribute names a file elsewhere and is not counted;
/// one under a `#[cfg]` attribute (on its own line or the same one) is.
/// Inline modules (`mod name { … }`) are part of their file and not counted.
///
/// Pass `env!("CARGO_MANIFEST_DIR")`. The `CARGO_MANIFEST_DIR` that `cargo
/// test` sets for the test process is preferred to it: a shared target dir can
/// hand a test the binary a since-deleted worktree built, whose baked-in path
/// points into that worktree (#275).
///
/// `at_least` is the positive control: the walk must see that many `.rs`
/// files, so an empty or wrong directory cannot pass.
///
/// # Panics
///
/// On any file no `mod` line reaches, any `mod` line without its file, or a
/// walk that saw fewer than `at_least` files.
pub fn assert_every_file_is_a_module(manifest_dir: &str, at_least: usize) {
    let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(manifest_dir));
    let program = manifest_dir.join("tests").join("it");
    let report = check_program(&program);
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
    // directories holding any `.rs` file.
    let mut on_disk = BTreeSet::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for path in entries.flatten().map(|e| e.path()) {
            let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) else {
                continue;
            };
            if path.is_dir() {
                if holds_rust(&path) {
                    on_disk.insert(stem);
                }
            } else if path.extension().is_some_and(|x| x == "rs") && path.file_name() != root_name {
                report.files += 1;
                on_disk.insert(stem);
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
}
