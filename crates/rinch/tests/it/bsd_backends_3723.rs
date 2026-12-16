//! Notifications, global hotkeys and a window's Wayland/X11 identity work on
//! the BSDs as on Linux (#3723).
//!
//! FreeBSD, DragonFly, NetBSD and OpenBSD run the same freedesktop stack as
//! Linux: the notification service over D-Bus, the desktop portal, and winit's
//! X11 and Wayland backends. rinch's code for them is under the `freedesktop`
//! cfg alias (`build.rs`), and CI's `check-freebsd` cross-checks it with
//! `notifications` and `global-hotkeys` on. What that code names must be built
//! on the BSDs too, or the cfg compiles there only by luck of a dependency
//! table: before #3723 `ordered-stream`, which the freedesktop notification
//! backend joins its signal streams with, and the Wayland crates the shell
//! reads errors and logs through, were declared for Linux alone. This pins
//! the manifest.

use super::tokio_targets_3395::{TOKIO_TABLE, tables_declaring};

/// The table of the dependencies only Linux builds.
const LINUX_TABLE: &str = "[target.'cfg(target_os = \"linux\")'.dependencies]";

/// The dependencies a feature turns on (`"dep:name"` and `"name/feature"`
/// entries name a dependency; a bare `"feature"` names another feature).
fn feature_deps(manifest: &str, feature: &str) -> Vec<String> {
    let start = format!("{feature} = [");
    let mut lines = manifest.lines().map(str::trim);
    let mut deps = Vec::new();
    if lines.by_ref().any(|line| line == start) {
        for line in lines.take_while(|line| *line != "]") {
            for entry in line.split(',').map(str::trim) {
                if let Some(dep) = entry.trim_matches('"').strip_prefix("dep:") {
                    deps.push(dep.to_string());
                }
            }
        }
    }
    deps
}

/// The dependencies `feature` turns on that only Linux builds.
fn linux_only_deps(manifest: &str, feature: &str) -> Vec<String> {
    feature_deps(manifest, feature)
        .into_iter()
        .filter(|dep| {
            let tables = tables_declaring(manifest, dep);
            !tables.is_empty() && tables.iter().all(|t| t == LINUX_TABLE)
        })
        .collect()
}

#[test]
fn notifications_and_hotkeys_build_nothing_for_linux_alone() {
    let manifest = include_str!("../../Cargo.toml");
    for feature in ["notifications", "global-hotkeys"] {
        assert!(
            !feature_deps(manifest, feature).is_empty(),
            "the manifest has a `{feature}` feature with dependencies"
        );
        assert_eq!(
            linux_only_deps(manifest, feature),
            Vec::<String>::new(),
            "`{feature}` runs the same freedesktop backends on the BSDs as on Linux \
             (#3723): each dependency it names is declared for the BSDs too"
        );
    }
}

#[test]
fn the_wayland_crates_the_shell_names_are_built_on_the_bsds() {
    let manifest = include_str!("../../Cargo.toml");
    for dep in [
        "wayland-client",
        "wayland-backend",
        "calloop-wayland-source",
    ] {
        assert_eq!(
            tables_declaring(manifest, dep),
            vec![TOKIO_TABLE.to_string()],
            "{dep}: winit's Wayland backend runs on Linux and the BSDs, and so does \
             the shell code that names it (#3723)"
        );
    }
}

/// Positive control: the manifest as it was before #3723 is rejected.
#[test]
fn the_check_rejects_the_manifest_before_3723() {
    let before = "\
[target.'cfg(target_os = \"linux\")'.dependencies]
ordered-stream = { version = \"0.2\", optional = true }
wayland-client = { version = \"0.31\", optional = true }
[target.'cfg(any(target_os = \"linux\", target_os = \"freebsd\", target_os = \"dragonfly\", target_os = \"netbsd\", target_os = \"openbsd\"))'.dependencies]
zbus = { version = \"5\", optional = true }
[features]
notifications = [
    \"dep:zbus\", \"dep:ordered-stream\",
    \"tokio/rt\",
]
";
    assert_eq!(
        feature_deps(before, "notifications"),
        vec!["zbus".to_string(), "ordered-stream".to_string()]
    );
    assert_eq!(
        linux_only_deps(before, "notifications"),
        vec!["ordered-stream".to_string()]
    );
    assert_eq!(
        tables_declaring(before, "wayland-client"),
        vec![LINUX_TABLE.to_string()]
    );
}
