//! rinch builds tokio only on the platforms whose code runs a tokio runtime
//! (#3395): the freedesktop D-Bus clients on Linux and rfd's portal dialogs on
//! Linux and the BSDs. A feature's `dep:tokio` cannot be limited to a target,
//! so the dependency's own table is what keeps tokio out of macOS, Windows,
//! Android and browser builds. Before #3395 it sat in the every-native-target
//! table, and `windowing` (#3277) built tokio on macOS and Windows for a
//! colour-scheme reader that exists only on Linux.
//!
//! Measured with `cargo tree -p rinch --all-features --target <t> -e normal -i
//! tokio`: nothing to print for `x86_64-pc-windows-msvc`,
//! `aarch64-apple-darwin` and `wasm32-unknown-unknown`, where rinch appeared
//! before. This test pins the manifest that gives that answer.

/// The one table that may declare rinch's normal `tokio` dependency: the
/// union of the cfgs of rinch's code that names `tokio`.
pub(super) const TOKIO_TABLE: &str = "[target.'cfg(any(target_os = \"linux\", target_os = \"freebsd\", \
     target_os = \"dragonfly\", target_os = \"netbsd\", target_os = \"openbsd\"))'.dependencies]";

/// The header of every table in `manifest` that declares a `tokio` key.
/// Dev-dependency tables are left out: a test's tokio reaches no consumer.
fn tables_declaring_tokio(manifest: &str) -> Vec<String> {
    tables_declaring(manifest, "tokio")
}

/// The header of every table in `manifest` that declares the dependency
/// `key`, dev-dependency tables left out. Shared with
/// `tray_backends_3716.rs`.
pub(super) fn tables_declaring(manifest: &str, key: &str) -> Vec<String> {
    let mut table = String::new();
    let mut found = Vec::new();
    let own_table = format!(".{key}]");
    let inline = format!("{key} =");
    let dotted = format!("{key}.");
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            table = line.to_string();
            // A table of its own: `[target.'cfg(unix)'.dependencies.tokio]`.
            if let Some(parent) = line.strip_suffix(own_table.as_str())
                && (parent.ends_with(".dependencies") || parent == "[dependencies")
            {
                found.push(format!("{parent}]"));
            }
        } else if (line.starts_with(inline.as_str()) || line.starts_with(dotted.as_str()))
            && !table.ends_with("dev-dependencies]")
        {
            found.push(table.clone());
        }
    }
    found
}

#[test]
fn tokio_is_declared_only_for_linux_and_the_bsds() {
    let manifest = include_str!("../../Cargo.toml");
    assert_eq!(
        tables_declaring_tokio(manifest),
        vec![TOKIO_TABLE.to_string()],
        "rinch's tokio must be declared once, in the Linux-and-BSD table: \
         anywhere else a feature's `dep:tokio` builds it on macOS, Windows or \
         Android, where no code of rinch uses it (#3395)"
    );
}

/// Positive control: the manifest as it was before #3395 is rejected.
#[test]
fn the_check_rejects_tokio_in_the_native_table() {
    let before = "\
[target.'cfg(not(all(target_arch = \"wasm32\", target_os = \"unknown\")))'.dependencies]
rfd = { workspace = true, optional = true }
tokio = { workspace = true, optional = true }
[target.'cfg(target_os = \"linux\")'.dev-dependencies]
tokio = { workspace = true, features = [\"sync\"] }
";
    let found = tables_declaring_tokio(before);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_ne!(found, vec![TOKIO_TABLE.to_string()]);

    // And tokio as a table of its own, outside the Linux-and-BSD cfg.
    let own_table = "[target.'cfg(unix)'.dependencies.tokio]\nworkspace = true\n";
    assert_eq!(
        tables_declaring_tokio(own_table),
        vec!["[target.'cfg(unix)'.dependencies]".to_string()]
    );
}
