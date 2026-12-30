//! Every `pub` field of a component struct must be read by that component
//! (issue #474).
//!
//! A prop that `render` never reads compiles, documents, appears in `Debug`,
//! and does nothing. There is no warning for it and no type that forbids it:
//! #474 found **36** such props across 21 of this crate's 72 components, 34 of
//! them documented in `docs/src/guide/component-props.md` as if they worked.
//! This test is the ratchet the issue asked for — it reads the crate's own
//! sources and fails when a component declares a field no `impl` of that same
//! component mentions.
//!
//! ## What it checks
//!
//! For every struct `S` with an impl of a trait whose path ends in `Component`
//! (`impl Component for S`, `impl rinch_core::Component for S`, #3054),
//! every `pub` field `f` of
//! `S` must appear as `self.f` somewhere in an `impl` **of `S`** other than its
//! `Debug` and `Default` impls. Reading a field only in `Default` is exactly
//! the trap that hid `TextInput::radius`: `close_on_escape: true` in a `Default`
//! impl reads like working code.
//!
//! ## Why source text rather than something stronger
//!
//! Rust cannot enumerate a struct's fields at runtime, and no derive can
//! observe whether `render` *read* one. The two mechanical alternatives are a
//! `#[component]` macro lint — which would catch none of these, since every
//! component here is a hand-written `struct` + `impl Component` and the macro is
//! for *user* components — and destructuring `self` in `render` without `..`,
//! which is compiler-enforced but is 59 files of churn and fights the `Debug`
//! impls. So: source text, today, with the debt visible in `ALLOWLIST` — which
//! #707 took from nine entries to one.
//!
//! ## Known limits (this is a floor, not a ceiling)
//!
//! It finds props nothing reads. It does **not** find:
//!
//! - a prop read only inside a helper that is itself never called, or one read
//!   into a value that is then discarded;
//! - a prop **read into a custom property no stylesheet spends** — the read is
//!   real, the effect is nil. `Modal::overlay_opacity` was exactly that until
//!   #646 wired the two sheets, and #474's hand sweep caught it where this scan
//!   could not;
//! - a prop reached through a binding rather than `self` (`let me = self; …
//!   me.radius`) — that reports a false *positive*, which errs safe;
//! - a `self.field` inside a **doc comment or a string literal**, which counts
//!   as a read. Measured; no component does it today.
//! - a struct or impl a macro expands to, and an impl of `Component` renamed
//!   by a `use … as`.
//!
//! A field read by *any* impl of its own struct counts as read, including one
//! only a `class_string()` helper touches — which is right, since that helper's
//! output is what `render` applies.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use quote::ToTokens;
use syn::{Item, ItemImpl, ItemStruct, Type, Visibility};

/// Props that are declared, documented, and still not wired — the debt #474
/// catalogued, with the sub-cluster each belongs to. Every entry must name a
/// live reason: **this list may only shrink**. It started at 31, stood at 9
/// after #474's own three PRs, and #707 took eight of those nine.
///
/// Three of #474's four categories are closed. **A** (overlay behaviour) landed
/// with the dismiss stack, `data-trap-focus` and `DomScroll::set_scroll_locked`;
/// **B** (styling) with the five `radius` props, `CloseButton::icon_size` and
/// the two `overlay_opacity`; **C** (a parent prop whose child's twin works)
/// with `List::icon`, the two `Stepper` icons, `Stepper::allow_next_steps_select`,
/// `RadioGroup::size` and `Accordion::disable_chevron_rotation`. **D** (content
/// and input props) is all but one: the two `description`s landed.
///
/// `Textarea::max_rows` was the one exception to all of this — wired during
/// #707, then **reverted**, because a `max-height` could not yet do what the
/// prop means on a rinch `<textarea>`: before #297/#1152 the control's
/// content height was a `min-height` rinch wrote, and one `min-height` always
/// beats another `max-height` in CSS. #715 closed that gap (the control's
/// `rows` is now a Taffy *measure*, so `max-height` binds), and `max_rows` is
/// wired for real — the list is empty again.
const ALLOWLIST: &[(&str, &str)] = &[];

/// The items of a source file, those of its inline modules included (a
/// `#[cfg(test)]` module's are not).
fn items_of(items: Vec<Item>, out: &mut Vec<Item>) {
    for item in items {
        match item {
            Item::Mod(module) => {
                let test = module.attrs.iter().any(|a| {
                    a.path().is_ident("cfg")
                        && a.parse_args::<syn::Ident>().is_ok_and(|i| i == "test")
                });
                if let Some((_, inner)) = module.content.filter(|_| !test) {
                    items_of(inner, out);
                }
            }
            item => out.push(item),
        }
    }
}

/// The last segment of the trait an impl implements, however its path is
/// written. `None` for an inherent impl.
fn trait_name(item: &ItemImpl) -> Option<String> {
    let (_, path, _) = item.trait_.as_ref()?;
    Some(path.segments.last()?.ident.to_string())
}

/// The name of the type an impl is for.
fn self_name(item: &ItemImpl) -> Option<String> {
    let Type::Path(ty) = item.self_ty.as_ref() else {
        return None;
    };
    Some(ty.path.segments.last()?.ident.to_string())
}

/// Does `text` mention `self . <field>` as a whole field name?
///
/// **Whitespace between `self`, the dot and the field is tolerated, and that is
/// load-bearing.** `cargo fmt` wraps a long expression as `self`⏎`.overlay_opacity`,
/// and a literal `self.<field>` search calls that field unread — so a reformat
/// with no behaviour change whatsoever flips a prop's status and turns this test
/// red or green for nothing. Measured on `Drawer::overlay_opacity`, which sat in
/// the allowlist for exactly that reason until #646.
fn reads_field(text: &str, field: &str) -> bool {
    let mut from = 0;
    while let Some(at) = text[from..].find("self") {
        let start = from + at;
        from = start + "self".len();

        // `myself.field` is not a read of `self`.
        if text[..start]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
        {
            continue;
        }

        let Some(after_dot) = text[from..].trim_start().strip_prefix('.') else {
            continue;
        };
        let Some(tail) = after_dot.trim_start().strip_prefix(field) else {
            continue;
        };
        if !tail.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
            return true;
        }
    }
    false
}

/// The names of a struct's `pub` fields.
fn pub_fields(item: &ItemStruct) -> Vec<String> {
    item.fields
        .iter()
        .filter(|f| matches!(f.vis, Visibility::Public(_)))
        .filter_map(|f| f.ident.as_ref().map(ToString::to_string))
        .collect()
}

/// The `.rs` files under `dir`, recursively, sorted.
fn rs_files_under(dir: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .expect("a readable directory")
        .map(|e| e.expect("a readable dir entry").path())
        .collect();
    entries.sort();
    let mut out = Vec::new();
    for path in entries {
        if path.is_dir() {
            out.extend(rs_files_under(&path));
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    out
}

/// The crate's top-level modules, each as the files that make it up: `foo.rs`
/// together with everything under `foo/` (its child modules, such as
/// `color_input/classes.rs`), or a `foo/` directory module on its own
/// (`stepper/mod.rs` and its children). A component's impls may sit in any
/// file of its module. `styles/` is not read: the CSS lives there, and it
/// declares no component.
fn module_sources(src_dir: &Path) -> Vec<Vec<PathBuf>> {
    let mut entries: Vec<_> = std::fs::read_dir(src_dir)
        .expect("the crate has a src/ directory")
        .map(|e| e.expect("a readable dir entry").path())
        .collect();
    entries.sort();
    let mut modules = Vec::new();
    for path in &entries {
        if path.file_name().is_some_and(|n| n == "styles") {
            continue;
        }
        if path.is_dir() {
            // A directory module, unless the `foo.rs` beside it owns it.
            if !path.with_extension("rs").exists() {
                modules.push(rs_files_under(path));
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            let mut files = vec![path.clone()];
            let children = path.with_extension("");
            if children.is_dir() {
                files.extend(rs_files_under(&children));
            }
            modules.push(files);
        }
    }
    modules
}

/// Adds to `unread` every `<Struct>::<field>` of a component among one
/// module's `sources` that no impl of `<Struct>` there reads, and returns how
/// many component structs it found.
fn scan_module(sources: &[String], unread: &mut BTreeSet<String>) -> usize {
    // Each file is parsed on its own; the items of a module and its child
    // modules are then scanned as one, so a field read in
    // `color_input/classes.rs` counts as read.
    let mut items = Vec::new();
    for src in sources {
        let file = syn::parse_file(src).expect("a source file that parses");
        items_of(file.items, &mut items);
    }
    let impls: Vec<&ItemImpl> = items
        .iter()
        .filter_map(|i| match i {
            Item::Impl(i) => Some(i),
            _ => None,
        })
        .collect();

    let component_names: BTreeSet<String> = impls
        .iter()
        .filter(|i| trait_name(i).as_deref() == Some("Component"))
        .filter_map(|i| self_name(i))
        .collect();

    let mut components_seen = 0;
    for name in &component_names {
        let Some(decl) = items.iter().find_map(|i| match i {
            Item::Struct(s) if s.ident == name.as_str() => Some(s),
            _ => None,
        }) else {
            continue;
        };
        components_seen += 1;

        // Every impl of this struct that is not Debug/Default. As tokens, so
        // a macro body (`rsx!`) is read and a plain comment is not.
        let reading_text: String = impls
            .iter()
            .filter(|i| self_name(i).as_deref() == Some(name.as_str()))
            .filter(|i| !matches!(trait_name(i).as_deref(), Some("Debug" | "Default")))
            .map(|i| i.to_token_stream().to_string())
            .collect::<Vec<_>>()
            .join("\n");

        for field in pub_fields(decl) {
            if field.starts_with('_') {
                continue; // an internal channel, not a prop
            }
            if !reads_field(&reading_text, &field) {
                unread.insert(format!("{name}::{field}"));
            }
        }
    }
    components_seen
}

/// Every `<Struct>::<field>` in this crate that no impl of `<Struct>` reads.
fn unread_props() -> BTreeSet<String> {
    let src_dir = rinch_core::test_program::manifest_dir().join("src");
    let mut unread = BTreeSet::new();
    let mut components_seen = 0usize;

    for files in module_sources(&src_dir) {
        let sources: Vec<String> = files
            .iter()
            .map(|path| std::fs::read_to_string(path).expect("a readable source file"))
            .collect();
        components_seen += scan_module(&sources, &mut unread);
    }

    // Positive control: the scan found components at all. A parser that matched
    // nothing would otherwise report a clean tree (see "the silences").
    assert!(
        components_seen >= 60,
        "the scan found only {components_seen} component structs — the parser, \
         not the crate, is what changed"
    );

    unread
}

/// A dead field is found whichever way the impl names the trait (#3054).
#[test]
fn a_component_impl_is_found_by_any_path_to_the_trait() {
    let source = r#"
        pub struct Bare { pub read: u8, pub dead: u8 }
        impl Component for Bare { fn render(&self) { self.read; } }
        pub struct Pathed { pub dead: u8 }
        impl rinch_core::Component for Pathed {}
        mod inner {
            pub struct Rooted<T> { pub dead: T }
            impl<T> ::rinch_core::dom::Component for Rooted<T> {}
        }
    "#;
    let mut unread = BTreeSet::new();
    assert_eq!(scan_module(&[source.to_string()], &mut unread), 3);
    let unread: Vec<&str> = unread.iter().map(String::as_str).collect();
    assert_eq!(unread, ["Bare::dead", "Pathed::dead", "Rooted::dead"]);
}

#[test]
fn every_component_prop_is_read_or_allowlisted() {
    let unread = unread_props();
    let allowed: BTreeSet<&str> = ALLOWLIST.iter().map(|(p, _)| *p).collect();

    let undeclared: Vec<&String> = unread
        .iter()
        .filter(|p| !allowed.contains(p.as_str()))
        .collect();

    assert!(
        undeclared.is_empty(),
        "these component props are declared and never read — wire them, or add \
         them to ALLOWLIST with the issue that tracks the behaviour:\n{}",
        undeclared
            .iter()
            .map(|p| format!("  {p}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn the_allowlist_does_not_outlive_its_entries() {
    let unread = unread_props();

    let stale: Vec<&str> = ALLOWLIST
        .iter()
        .map(|(p, _)| *p)
        .filter(|p| !unread.contains(*p))
        .collect();

    assert!(
        stale.is_empty(),
        "these ALLOWLIST entries are now read — delete them, so the list keeps \
         meaning what it says:\n{}",
        stale
            .iter()
            .map(|p| format!("  {p}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}
