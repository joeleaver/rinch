//! Every file under `crates/rinch-web/tests/` is in a test program.
//!
//! Most of rinch-web's browser tests are modules of a few merged programs
//! (`tests/<area>/main.rs`). A file no `mod` line names is compiled by nothing:
//! its tests do not run, and that looks exactly like passing. This reads the
//! sources the way cargo and rustc find them, on the host, where the `test`
//! shards run it.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn tests_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../rinch-web/tests")
        .canonicalize()
        .unwrap()
}

/// Every `.rs` file under `dir`.
fn rust_files(dir: &Path, found: &mut BTreeSet<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.insert(path.canonicalize().unwrap());
        }
    }
}

/// The programs cargo discovers in `tests`: `X.rs`, and `X/main.rs`.
fn programs(tests: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut single, mut merged) = (Vec::new(), Vec::new());
    for entry in fs::read_dir(tests).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            let main = path.join("main.rs");
            if main.is_file() {
                merged.push(main);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            single.push(path);
        }
    }
    (single, merged)
}

/// A `#[path = "…"]` on a module.
fn path_attribute(attrs: &[syn::Attribute]) -> Option<String> {
    attrs.iter().find_map(|attr| {
        if !attr.path().is_ident("path") {
            return None;
        }
        match &attr.meta.require_name_value().unwrap().value {
            syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(path),
                ..
            }) => Some(path.value()),
            _ => panic!("a `#[path]` that is not a string"),
        }
    })
}

fn parse(file: &Path) -> syn::File {
    syn::parse_file(&fs::read_to_string(file).unwrap())
        .unwrap_or_else(|e| panic!("{}: {e}", file.display()))
}

/// Add `file` and the modules it names to `reached`. `children` is the
/// directory its `mod x;` lines look in.
fn walk(file: &Path, children: &Path, reached: &mut BTreeSet<PathBuf>) {
    reached.insert(file.canonicalize().unwrap());
    for item in parse(file).items {
        let syn::Item::Mod(module) = item else {
            continue;
        };
        if let Some((_, inline)) = module.content {
            assert!(
                !inline.iter().any(|i| matches!(
                    i,
                    syn::Item::Mod(m) if m.content.is_none()
                )),
                "{}: a `mod x;` inside an inline module is not followed here",
                file.display()
            );
            continue;
        }
        let name = module.ident.to_string();
        if let Some(path) = path_attribute(&module.attrs) {
            let target = file.parent().unwrap().join(path);
            let children = target.with_extension("");
            walk(&target, &children, reached);
        } else {
            let flat = children.join(format!("{name}.rs"));
            let nested = children.join(&name).join("mod.rs");
            let target = if flat.is_file() { flat } else { nested };
            walk(&target, &children.join(&name), reached);
        }
    }
}

#[test]
fn every_file_is_in_a_program() {
    let tests = tests_dir();
    // Cargo finds the programs by itself. A `[[test]]` section or
    // `autotests = false` would make `programs` above wrong.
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
    let (single, merged) = programs(&tests);
    for program in single.iter().chain(&merged) {
        walk(program, program.parent().unwrap(), &mut reached);
    }
    let lost: Vec<_> = all
        .difference(&reached)
        .map(|p| p.strip_prefix(&tests).unwrap().display().to_string())
        .collect();
    assert!(
        lost.is_empty(),
        "in no test program, so their tests never run (add a `mod` line to the \
         area's main.rs): {lost:?}"
    );
}

/// A merged program's tests are `#[page_test]`s: a plain `#[wasm_bindgen_test]`
/// there would run in the program's own page, which the modules' pages share.
#[test]
fn a_merged_module_has_no_plain_test() {
    let (_, merged) = programs(&tests_dir());
    assert!(!merged.is_empty(), "positive control: no merged program");
    for main in merged {
        let mut files = BTreeSet::new();
        walk(&main, main.parent().unwrap(), &mut files);
        for file in files {
            for item in parse(&file).items {
                let syn::Item::Fn(function) = item else {
                    continue;
                };
                assert!(
                    !function.attrs.iter().any(|a| a
                        .path()
                        .segments
                        .last()
                        .is_some_and(|s| s.ident == "wasm_bindgen_test")),
                    "{}: `{}` must be a `#[page_test]`",
                    file.display(),
                    function.sig.ident
                );
            }
        }
    }
}

/// A file that is a program by itself costs a wasm-bindgen pass and a browser
/// start in each browser, so it says why it is one.
#[test]
fn a_program_of_its_own_says_why() {
    let (single, _) = programs(&tests_dir());
    for file in single {
        assert!(
            fs::read_to_string(&file)
                .unwrap()
                .contains("//! **A program of its own**"),
            "{}: make it a module of an area's program, or say why it cannot be \
             (`//! **A program of its own**: …`)",
            file.display()
        );
    }
}
