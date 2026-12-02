//! The check every grouped test program (`tests/<area>/main.rs`) runs on
//! itself: cargo builds only the files its `mod` lines reach, so a file added
//! to the directory without one would never be compiled, and its tests would
//! silently not run. `docs/internals/ci.md`, "rinch-dom's test programs".

use std::collections::BTreeSet;

/// Every `.rs` file in `dir` other than `main.rs` is declared by a `mod` line
/// of `main_rs` (the program's own source), and every such line names a file
/// that exists. A `mod` line under a `#[path]` attribute names a file
/// elsewhere (this one, say) and is not counted. `at_least` is the positive
/// control: the walk must see that many files, so an empty or wrong `dir`
/// cannot pass.
pub fn assert_every_file_is_a_module(dir: &str, main_rs: &str, at_least: usize) {
    let mut declared = BTreeSet::new();
    let mut under_path = false;
    for line in main_rs.lines() {
        if let Some(name) = line.strip_prefix("mod ").and_then(|l| l.strip_suffix(';'))
            && !under_path
        {
            declared.insert(name);
        }
        under_path = line.starts_with("#[path");
    }
    let on_disk: BTreeSet<String> = std::fs::read_dir(dir)
        .expect("the program's directory")
        .map(|e| e.expect("a directory entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "rs"))
        .map(|p| p.file_stem().unwrap().to_string_lossy().into_owned())
        .filter(|stem| stem != "main")
        .collect();
    assert!(on_disk.len() >= at_least, "found only {on_disk:?} in {dir}");
    let undeclared: Vec<_> = on_disk
        .iter()
        .filter(|s| !declared.contains(s.as_str()))
        .collect();
    assert!(
        undeclared.is_empty(),
        "no `mod` line in main.rs reaches {undeclared:?}"
    );
    let missing: Vec<_> = declared.iter().filter(|s| !on_disk.contains(**s)).collect();
    assert!(
        missing.is_empty(),
        "main.rs declares {missing:?}, which have no file"
    );
}
