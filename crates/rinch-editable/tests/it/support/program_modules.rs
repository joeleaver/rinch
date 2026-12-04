//! The check this test program runs on itself: cargo compiles only the files
//! its `mod` lines reach, so a file added under `tests/it/` without one would
//! never be built, and its tests would silently not run.
//!
//! The walk goes down every directory: a directory module (`x/mod.rs`, or a
//! file `x.rs` beside a directory `x/` of its children) is checked against its
//! own `mod` lines the same way.

use std::collections::BTreeSet;
use std::path::Path;

/// Every `.rs` file and directory under `dir` is reached by a `mod` line of
/// the module that owns it, starting at `dir/main.rs`, and every `mod` line
/// names a file or directory that exists. A `mod` line under a `#[path]`
/// attribute names a file elsewhere and is not counted. `at_least` is the
/// positive control: the walk must see that many files, so an empty or wrong
/// `dir` cannot pass.
pub fn assert_every_file_is_a_module(dir: &Path, at_least: usize) {
    let (seen, problems) = walk(dir);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert!(
        seen >= at_least,
        "found only {seen} module files under {}",
        dir.display()
    );
}

/// The number of module files the walk saw from `dir/main.rs` down, and what
/// is wrong.
pub fn walk(dir: &Path) -> (usize, Vec<String>) {
    let mut seen = 0;
    let mut problems = Vec::new();
    check(dir, &dir.join("main.rs"), &mut seen, &mut problems);
    (seen, problems)
}

fn check(dir: &Path, owner: &Path, seen: &mut usize, problems: &mut Vec<String>) {
    let source = match std::fs::read_to_string(owner) {
        Ok(source) => source,
        Err(e) => {
            problems.push(format!("{}: {e}", owner.display()));
            return;
        }
    };
    *seen += 1;
    let declared = declared_modules(&source);
    let mut on_disk = BTreeSet::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            problems.push(format!("{}: {e}", dir.display()));
            return;
        }
    };
    for entry in entries {
        let path = entry.expect("a directory entry").path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            on_disk.insert(name);
        } else if let Some(stem) = name.strip_suffix(".rs") {
            // This crate is on edition 2021: no `let` chains.
            if stem != "main" && stem != "mod" {
                on_disk.insert(stem.to_string());
            }
        }
    }
    for name in on_disk.difference(&declared) {
        let file = dir.join(format!("{name}.rs"));
        let path = if file.is_file() { file } else { dir.join(name) };
        problems.push(format!(
            "no `mod {name};` in {} reaches {}",
            owner.display(),
            path.display()
        ));
    }
    for name in declared.difference(&on_disk) {
        problems.push(format!(
            "{} declares `mod {name};`, which has no file",
            owner.display()
        ));
    }
    for name in declared.intersection(&on_disk) {
        let sub = dir.join(name);
        let file = dir.join(format!("{name}.rs"));
        if sub.is_dir() {
            // `x.rs` beside `x/` owns the directory's files; otherwise `x/mod.rs`.
            let sub_owner = if file.is_file() {
                file
            } else {
                sub.join("mod.rs")
            };
            check(&sub, &sub_owner, seen, problems);
        } else {
            *seen += 1;
        }
    }
}

/// The names of the `mod x;` lines of `source` (with any visibility), leaving
/// out a line under a `#[path]` attribute.
fn declared_modules(source: &str) -> BTreeSet<String> {
    let mut declared = BTreeSet::new();
    let mut under_path = false;
    for line in source.lines().map(str::trim) {
        let item = line
            .strip_prefix("pub(crate) ")
            .or_else(|| line.strip_prefix("pub "))
            .unwrap_or(line);
        if let Some(name) = item.strip_prefix("mod ").and_then(|l| l.strip_suffix(';')) {
            if !under_path {
                declared.insert(name.trim().to_string());
            }
        }
        if line.starts_with("#[path") {
            under_path = true;
        } else if !line.starts_with("#[") {
            under_path = false;
        }
    }
    declared
}

/// The check fails on what it is for, off the program's own tree: a file no
/// `mod` line reaches, at the top and one directory down, and a `mod` line with
/// no file.
#[test]
fn the_check_reports_an_unreached_file_at_any_depth() {
    let root = std::env::temp_dir().join(format!(
        "{}-program-modules-{}",
        env!("CARGO_PKG_NAME"),
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("area")).unwrap();
    let write = |path: &str, text: &str| std::fs::write(root.join(path), text).unwrap();
    write(
        "main.rs",
        "mod reached;\n#[cfg(feature = \"x\")]\nmod area;\n",
    );
    write("reached.rs", "");
    write("area/mod.rs", "pub mod inner;\n");
    write("area/inner.rs", "");
    let (seen, problems) = walk(&root);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(seen, 4, "main.rs, reached.rs, area/mod.rs, area/inner.rs");

    write("stray.rs", "");
    write("area/deep_stray.rs", "");
    write("area/mod.rs", "pub mod inner;\nmod gone;\n");
    let (_, problems) = walk(&root);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(problems.len(), 3, "{problems:?}");
    for unreached in [root.join("stray.rs"), root.join("area/deep_stray.rs")] {
        let unreached = unreached.display().to_string();
        assert!(
            problems.iter().any(|p| p.ends_with(&unreached)),
            "{unreached} not reported: {problems:?}"
        );
    }
    assert!(
        problems.iter().any(|p| p.contains("`mod gone;`")),
        "{problems:?}"
    );
}
