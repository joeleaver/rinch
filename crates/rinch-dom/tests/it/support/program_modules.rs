//! The check rinch-dom's test program (`tests/it/main.rs`) runs on itself:
//! cargo builds only the files its `mod` lines reach, so a file added under
//! `tests/it/` without one would never be compiled, and its tests would
//! silently not run. `docs/internals/ci.md`, "rinch-dom's test programs".

use std::collections::BTreeSet;
use std::path::Path;

/// The names a module file declares with a `mod <name>;` line (`pub` or not,
/// under a `#[cfg]` or not). A `mod` line under a `#[path]` attribute names a
/// file elsewhere and is not counted.
fn declared_modules(source: &str) -> BTreeSet<String> {
    let mut declared = BTreeSet::new();
    let mut under_path = false;
    for line in source.lines() {
        let line = line.trim_start();
        let decl = line.strip_prefix("pub ").unwrap_or(line);
        if let Some(name) = decl.strip_prefix("mod ").and_then(|l| l.strip_suffix(';'))
            && !under_path
        {
            declared.insert(name.to_string());
        }
        under_path = line.starts_with("#[path");
    }
    declared
}

/// Check one directory against the module file that owns it (`main.rs`,
/// `mod.rs`, or the `<dir>.rs` beside it), then each subdirectory. Returns how
/// many `.rs` files it saw, and pushes what is wrong onto `problems`.
fn check_dir(dir: &Path, owner: &Path, problems: &mut Vec<String>) -> usize {
    let source = std::fs::read_to_string(owner).expect("the module file");
    let declared = declared_modules(&source);
    let mut on_disk = BTreeSet::new();
    let mut subdirs = Vec::new();
    let mut seen = 0;
    for entry in std::fs::read_dir(dir).expect("the program's directory") {
        let path = entry.expect("a directory entry").path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            subdirs.push(path);
            on_disk.insert(name);
        } else if let Some(stem) = name.strip_suffix(".rs") {
            seen += 1;
            if path != owner {
                on_disk.insert(stem.to_string());
            }
        }
    }
    for name in on_disk.difference(&declared) {
        problems.push(format!(
            "no `mod` line in {} reaches {name}",
            owner.display()
        ));
    }
    for name in declared.difference(&on_disk) {
        problems.push(format!(
            "{} declares `mod {name};`, which has no file",
            owner.display()
        ));
    }
    for sub in subdirs {
        // A directory is a module's own (`<name>/mod.rs`) or the children of
        // the `<name>.rs` beside it.
        let mod_rs = sub.join("mod.rs");
        let beside = sub.with_extension("rs");
        let sub_owner = if mod_rs.is_file() { mod_rs } else { beside };
        if sub_owner.is_file() {
            seen += check_dir(&sub, &sub_owner, problems);
        } else {
            problems.push(format!("{} has no module file", sub.display()));
        }
    }
    seen
}

/// Every `.rs` file under `dir`, at any depth, is reached by a `mod` line of
/// the module file that owns its directory, and every such line names a file
/// that exists. `at_least` is the positive control: the walk must see that
/// many files, so an empty or wrong `dir` cannot pass.
pub fn assert_every_file_is_a_module(dir: &str, at_least: usize) {
    let dir = Path::new(dir);
    let mut problems = Vec::new();
    let seen = check_dir(dir, &dir.join("main.rs"), &mut problems);
    assert!(seen >= at_least, "found only {seen} files under {dir:?}");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
