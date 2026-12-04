//! The check each merged test program of this crate (`tests/it/`,
//! `tests/main_thread/`) runs on itself: cargo compiles only the files its
//! `mod` lines reach, so a file added under the program's directory without
//! one would never be built, and its tests would silently not run.
//!
//! Shared by both programs through `#[path]`, as the one file they both need
//! (`tests/support/` holds no program of its own: cargo builds only
//! `tests/*.rs` and `tests/*/main.rs`).

use std::collections::BTreeSet;
use std::path::Path;

/// Every `.rs` file and directory under `root` is reached by a `mod` line of
/// the file that owns its directory (`main.rs` at the root, else the
/// directory's `mod.rs`, or the `<dir>.rs` beside it), and every such line
/// names a file or directory that exists. A `mod` line under a `#[path]`
/// attribute names a file elsewhere and is not counted. Directories with no
/// `.rs` file in them (fixtures) are not modules and are skipped. `at_least`
/// is the positive control: the walk must see that many files, so an empty or
/// wrong `root` cannot pass.
pub fn assert_every_file_is_a_module(root: &Path, at_least: usize) {
    let mut seen = 0;
    let mut problems = Vec::new();
    walk(root, &root.join("main.rs"), &mut seen, &mut problems);
    assert!(
        seen >= at_least,
        "found only {seen} files under {}",
        root.display()
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The names `owner` declares with `mod <name>;` lines (any visibility, any
/// attributes on the lines above, except `#[path]`).
fn declared_modules(owner: &Path) -> BTreeSet<String> {
    let source = std::fs::read_to_string(owner)
        .unwrap_or_else(|e| panic!("reading {}: {e}", owner.display()));
    let mut declared = BTreeSet::new();
    let mut under_path = false;
    for line in source.lines() {
        let line = line.trim();
        let item = line
            .strip_prefix("pub(crate) ")
            .or_else(|| line.strip_prefix("pub(super) "))
            .or_else(|| line.strip_prefix("pub "))
            .unwrap_or(line);
        if let Some(name) = item.strip_prefix("mod ").and_then(|l| l.strip_suffix(';'))
            && !under_path
        {
            declared.insert(name.trim().to_owned());
        }
        if line.starts_with("#[path") {
            under_path = true;
        } else if !line.starts_with("#[") && !line.starts_with("//") && !line.is_empty() {
            under_path = false;
        }
    }
    declared
}

fn has_rust_files(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.filter_map(Result::ok).any(|e| {
            let p = e.path();
            p.extension().is_some_and(|x| x == "rs") || (p.is_dir() && has_rust_files(&p))
        })
    })
}

fn walk(dir: &Path, owner: &Path, seen: &mut usize, problems: &mut Vec<String>) {
    let declared = declared_modules(owner);
    let mut on_disk = BTreeSet::new();
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()))
        .map(|e| e.expect("a directory entry").path())
        .collect();
    entries.sort();
    for path in entries {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if !has_rust_files(&path) {
                continue;
            }
            on_disk.insert(name.clone());
            let inner = path.join("mod.rs");
            let beside = dir.join(format!("{name}.rs"));
            let sub_owner = if inner.exists() { inner } else { beside };
            if !sub_owner.exists() {
                problems.push(format!(
                    "{} has no mod.rs and no {name}.rs beside it",
                    path.display()
                ));
                continue;
            }
            walk(&path, &sub_owner, seen, problems);
        } else if path.extension().is_some_and(|x| x == "rs") {
            *seen += 1;
            if path == owner || name == "mod" || name == "main" {
                continue;
            }
            on_disk.insert(name);
        }
    }
    for name in on_disk.difference(&declared) {
        problems.push(format!(
            "no `mod {name};` line in {} reaches {}",
            owner.display(),
            dir.join(name).display()
        ));
    }
    for name in declared.difference(&on_disk) {
        problems.push(format!(
            "{} declares `mod {name};`, which has no file under {}",
            owner.display(),
            dir.display()
        ));
    }
}
