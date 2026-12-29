//! rinch-web's test programs, read the way cargo and rustc find them: which
//! files each program compiles, and every test in it with the `cfg`s it sits
//! under.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

pub fn tests_dir() -> PathBuf {
    rinch_core::test_program::manifest_dir()
        .join("../rinch-web/tests")
        .canonicalize()
        .unwrap()
}

/// Every `.rs` file under `dir`.
pub fn rust_files(dir: &Path, found: &mut BTreeSet<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.insert(path.canonicalize().unwrap());
        }
    }
}

/// A program cargo discovers in `tests`: `X.rs`, or `X/main.rs` (merged).
pub struct Program {
    /// What `--test` names it by.
    pub name: String,
    pub root: PathBuf,
    pub merged: bool,
}

pub fn programs(tests: &Path) -> Vec<Program> {
    let mut found = Vec::new();
    for entry in fs::read_dir(tests).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
        if path.is_dir() {
            let root = path.join("main.rs");
            if root.is_file() {
                found.push(Program {
                    name,
                    root,
                    merged: true,
                });
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(Program {
                name,
                root: path,
                merged: false,
            });
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// A test function of a program.
pub struct Test {
    pub file: PathBuf,
    /// Its name as the test runner prints and filters it: the module path
    /// from the program's root, then the function (`trap_focus::tabs_wrap`).
    pub path: String,
    /// Every `#[cfg(…)]` it is compiled under: its own, its modules' (at the
    /// `mod` line and inside the file) and those of the modules around them.
    /// All must hold.
    pub cfg: Vec<syn::Meta>,
    pub ignored: bool,
    /// A plain `#[wasm_bindgen_test]` (or one behind a `cfg_attr`), not a
    /// `#[page_test]`.
    pub plain: bool,
}

/// What one program compiles.
#[derive(Default)]
pub struct Sources {
    pub files: BTreeSet<PathBuf>,
    pub tests: Vec<Test>,
}

pub fn read(program: &Program) -> Sources {
    let mut sources = Sources::default();
    let context = Context {
        children: program.root.parent().unwrap().to_owned(),
        path: Vec::new(),
        cfg: Vec::new(),
        inline: false,
    };
    walk(&program.root, context, &mut sources);
    sources
}

/// Where a list of items sits.
#[derive(Clone)]
struct Context {
    /// The directory its `mod x;` lines look in.
    children: PathBuf,
    path: Vec<String>,
    cfg: Vec<syn::Meta>,
    /// Inside an inline `mod x { … }`, where `#[path]` resolves differently.
    inline: bool,
}

fn parse(file: &Path) -> syn::File {
    syn::parse_file(&fs::read_to_string(file).unwrap())
        .unwrap_or_else(|e| panic!("{}: {e}", file.display()))
}

/// The predicates of the `#[cfg(…)]`s among `attrs`.
fn cfgs(attrs: &[syn::Attribute]) -> impl Iterator<Item = syn::Meta> + '_ {
    attrs
        .iter()
        .filter(|a| a.path().is_ident("cfg"))
        .map(|a| a.parse_args().unwrap())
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

fn walk(file: &Path, mut context: Context, sources: &mut Sources) {
    sources.files.insert(file.canonicalize().unwrap());
    let parsed = parse(file);
    context.cfg.extend(cfgs(&parsed.attrs));
    items(file, &parsed.items, &context, sources);
}

fn items(file: &Path, items: &[syn::Item], context: &Context, sources: &mut Sources) {
    for item in items {
        match item {
            syn::Item::Mod(module) => self::module(file, module, context, sources),
            syn::Item::Fn(function) => test(file, function, context, sources),
            _ => {}
        }
    }
}

fn module(file: &Path, module: &syn::ItemMod, context: &Context, sources: &mut Sources) {
    let name = module.ident.to_string();
    let mut inner = context.clone();
    inner.path.push(name.clone());
    inner.cfg.extend(cfgs(&module.attrs));
    let path = path_attribute(&module.attrs);
    if let Some((_, content)) = &module.content {
        assert!(
            path.is_none(),
            "{}: a `#[path]` on an inline module is not followed here",
            file.display()
        );
        inner.children = context.children.join(&name);
        inner.inline = true;
        items(file, content, &inner, sources);
        return;
    }
    let target = match path {
        Some(path) => {
            assert!(
                !context.inline,
                "{}: a `#[path]` inside an inline module is not followed here",
                file.display()
            );
            file.parent().unwrap().join(path)
        }
        None => {
            let flat = context.children.join(format!("{name}.rs"));
            if flat.is_file() {
                flat
            } else {
                context.children.join(&name).join("mod.rs")
            }
        }
    };
    inner.children = if target.ends_with("mod.rs") {
        target.parent().unwrap().to_owned()
    } else {
        target.with_extension("")
    };
    inner.inline = false;
    walk(&target, inner, sources);
}

/// Whether `attr` names `wasm_bindgen_test`, directly or behind a `cfg_attr`.
fn is_plain_test(attr: &syn::Attribute) -> bool {
    attr.path().segments.last().unwrap().ident == "wasm_bindgen_test"
        || (attr.path().is_ident("cfg_attr")
            && attr
                .meta
                .require_list()
                .unwrap()
                .tokens
                .to_string()
                .contains("wasm_bindgen_test"))
}

fn test(file: &Path, function: &syn::ItemFn, context: &Context, sources: &mut Sources) {
    let attrs = &function.attrs;
    let plain = attrs.iter().any(is_plain_test);
    let page = attrs
        .iter()
        .any(|a| a.path().segments.last().unwrap().ident == "page_test");
    if !plain && !page {
        return;
    }
    let mut cfg = context.cfg.clone();
    cfg.extend(cfgs(attrs));
    let mut path = context.path.clone();
    path.push(function.sig.ident.to_string());
    sources.tests.push(Test {
        file: file.to_owned(),
        path: path.join("::"),
        cfg,
        ignored: attrs.iter().any(|a| a.path().is_ident("ignore")),
        plain,
    });
}
