//! The default features build on the BSDs (#3716), and each tray backend is
//! built only where rinch's code uses it.
//!
//! muda had no BSD backend before 0.17.2 (`E0432: could not find platform` in
//! its `platform_impl`), so with muda 0.15 `desktop`, rinch's default, did not
//! compile on FreeBSD, DragonFly, NetBSD or OpenBSD. Those desktops show the
//! tray through ksni, the StatusNotifierItem service Linux uses
//! (`tray::service`, under the `freedesktop` cfg alias of `build.rs`), and
//! `tray-icon` is the Windows and macOS backend: in the every-target table it
//! failed on the BSDs as muda did, and on Linux it was built and never called.
//! CI's `check-freebsd` cross-checks the code; this pins the manifests that
//! choose what it builds.

use super::tokio_targets_3395::{TOKIO_TABLE, tables_declaring};

/// Where Linux and the BSDs are not: the one table that may declare
/// `tray-icon`.
const TRAY_ICON_TABLE: &str = "[target.'cfg(not(any(target_os = \"linux\", \
     target_os = \"freebsd\", target_os = \"dragonfly\", target_os = \"netbsd\", \
     target_os = \"openbsd\")))'.dependencies]";

/// The first muda with a backend on the BSDs (0.17.0 and 0.17.1 had none).
const FIRST_BSD_MUDA: (u32, u32, u32) = (0, 17, 2);

/// The lowest version the workspace's `muda = "…"` requirement accepts, as
/// `(major, minor, patch)`: a missing patch is 0, which is what a caret
/// requirement such as `"0.17"` allows.
fn workspace_muda(manifest: &str) -> Option<(u32, u32, u32)> {
    let line = manifest
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("muda ="))?;
    let version = line.split('"').nth(1)?;
    let mut parts = version.split('.').map(|part| part.parse::<u32>().ok());
    let major = parts.next()??;
    let minor = parts.next()??;
    let patch = parts.next().unwrap_or(Some(0))?;
    Some((major, minor, patch))
}

#[test]
fn the_workspace_muda_has_a_bsd_backend() {
    let manifest = include_str!("../../../../Cargo.toml");
    let muda = workspace_muda(manifest).expect("the workspace names muda by a version");
    assert!(
        muda >= FIRST_BSD_MUDA,
        "muda {muda:?} has no BSD backend, so the default features do not build on \
         the BSDs (#3716); 0.17.2 is the first that has one"
    );
}

#[test]
fn each_tray_backend_is_built_only_where_it_runs() {
    let manifest = include_str!("../../Cargo.toml");
    assert_eq!(
        tables_declaring(manifest, "tray-icon"),
        vec![TRAY_ICON_TABLE.to_string()],
        "tray-icon is the Windows and macOS tray: anywhere else it is built for \
         nothing, and with an old muda it fails the BSD build"
    );
    assert_eq!(
        tables_declaring(manifest, "ksni"),
        vec![TOKIO_TABLE.to_string()],
        "ksni is the tray on Linux and every BSD, so it is declared in their table"
    );
}

/// Positive control: the manifests as they were before #3716 are rejected.
#[test]
fn the_checks_reject_the_manifests_before_3716() {
    assert_eq!(workspace_muda("muda = \"0.15\"\n"), Some((0, 15, 0)));
    assert!(workspace_muda("muda = \"0.15\"\n").unwrap() < FIRST_BSD_MUDA);
    // "0.17" accepts 0.17.0, which has no BSD backend either.
    assert!(workspace_muda("muda = \"0.17\"\n").unwrap() < FIRST_BSD_MUDA);
    assert!(workspace_muda("muda = \"0.17.2\"\n").unwrap() >= FIRST_BSD_MUDA);

    let before = "\
[dependencies]
muda = { workspace = true, optional = true }
tray-icon = { workspace = true, optional = true }
[target.'cfg(target_os = \"linux\")'.dependencies]
ksni = { workspace = true, optional = true }
";
    assert_eq!(
        tables_declaring(before, "tray-icon"),
        vec!["[dependencies]".to_string()]
    );
    assert_eq!(
        tables_declaring(before, "ksni"),
        vec!["[target.'cfg(target_os = \"linux\")'.dependencies]".to_string()]
    );
}
