//! The desktop entry rinch writes, and when it steps aside (#1641, #3412).
//! Every test works in a temporary directory of its own, passed explicitly:
//! none reads the environment's `XDG_*` variables or touches the real
//! `~/.local/share`.

use super::{
    DataDirs, ensure_desktop_entry_in, entry_paths_for, icon_stub_carries, install_wayland_icon_in,
    install_wayland_icon_with, retire_shadowing_stub_in, write_desktop_entry_stub,
};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// A fresh, empty directory for one test.
fn scratch(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("rinch-desktop-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

/// The icon stub never replaces the app's own launcher in the user's
/// applications directory (an app whose installer writes its launcher
/// there lost it to a NoDisplay stub on every start, and left the menu).
/// Nothing there, or an earlier stub, may be written.
#[test]
fn the_icon_stub_never_replaces_a_users_launcher() {
    let root = scratch("icon-stub");
    let launcher = root.join("notes.desktop");
    std::fs::write(
        &launcher,
        "[Desktop Entry]\nType=Application\nName=Notes\nExec=/opt/notes\n",
    )
    .unwrap();
    assert_eq!(icon_stub_carries(&launcher), None);
    let stub = root.join("stub.desktop");
    std::fs::write(
        &stub,
        "[Desktop Entry]\nType=Application\nName=stub\nIcon=/x.png\nNoDisplay=true\n",
    )
    .unwrap();
    assert_eq!(icon_stub_carries(&stub).as_deref(), Some(""));
    assert_eq!(
        icon_stub_carries(&root.join("absent.desktop")).as_deref(),
        Some("")
    );
    // A launcher the user hid through a menu editor: `NoDisplay=true`
    // beside its own `Exec=`. It is the user's, not a stub.
    let hidden = root.join("hidden.desktop");
    std::fs::write(
        &hidden,
        "[Desktop Entry]\nType=Application\nName=Notes\nExec=/opt/x\nNoDisplay=true\n",
    )
    .unwrap();
    assert_eq!(icon_stub_carries(&hidden), None);
    let _ = std::fs::remove_dir_all(&root);
}

fn tiny_png() -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, 2, 2);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&[200u8; 16]).unwrap();
    }
    out
}

/// `install_wayland_icon` itself (through its data-directory half) leaves
/// a launcher it does not own byte for byte as it was — the app's own and
/// a user-hidden one alike — and writes its stub where there is none.
#[test]
fn installing_the_icon_keeps_a_launcher_it_does_not_own() {
    let root = scratch("icon-install");
    let apps = root.join("applications");
    std::fs::create_dir_all(&apps).unwrap();
    let png = tiny_png();
    for (id, text) in [
        (
            "notes",
            "[Desktop Entry]\nType=Application\nName=Notes\nExec=/opt/notes\n",
        ),
        (
            "hidden",
            "[Desktop Entry]\nType=Application\nName=Hidden\nExec=/opt/x\nNoDisplay=true\n",
        ),
    ] {
        let path = apps.join(format!("{id}.desktop"));
        std::fs::write(&path, text).unwrap();
        install_wayland_icon_in(&root, id, &png);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "{id}");
    }
    // Nothing there: the stub is written, naming the icon it installed.
    install_wayland_icon_in(&root, "fresh", &png);
    let stub = std::fs::read_to_string(apps.join("fresh.desktop")).unwrap();
    assert!(stub.contains("NoDisplay=true"), "{stub}");
    assert!(stub.contains("rinch/icons/fresh.png"), "{stub}");
    assert!(root.join("rinch/icons/fresh.png").exists());
    assert!(stub.contains("X-Rinch-Stub=true"), "{stub}");
    // An icon stub from before the marker is replaced (here: rewritten in
    // place), and carries the marker from then on.
    std::fs::write(
        apps.join("fresh.desktop"),
        "[Desktop Entry]\nType=Application\nName=fresh\nIcon=/old.png\nNoDisplay=true\n",
    )
    .unwrap();
    install_wayland_icon_in(&root, "fresh", &png);
    let again = std::fs::read_to_string(apps.join("fresh.desktop")).unwrap();
    assert!(again.contains("rinch/icons/fresh.png"), "{again}");
    assert!(again.contains("X-Rinch-Stub=true"), "{again}");
    // The global-hotkeys stub, as `ensure_desktop_entry` writes it: it is
    // rinch's own, so it gets the icon, and keeps the `Exec=` the portal
    // needs.
    let exe = std::path::Path::new("/opt/keys/bin");
    let written = write_desktop_entry_stub(&root, "keys", exe)
        .unwrap()
        .unwrap();
    let before = std::fs::read_to_string(&written).unwrap();
    assert!(before.contains("X-Rinch-Stub=true"), "{before}");
    install_wayland_icon_in(&root, "keys", &png);
    let keys = std::fs::read_to_string(&written).unwrap();
    assert!(keys.contains("rinch/icons/keys.png"), "{keys}");
    assert!(keys.contains("Exec=\"/opt/keys/bin\""), "{keys}");
    assert!(keys.contains("X-Rinch-Generated=global-hotkeys"), "{keys}");
    assert!(keys.contains("X-Rinch-Stub=true"), "{keys}");
    assert_eq!(keys.matches("Exec=").count(), 1, "{keys}");
    // Installing again changes nothing.
    install_wayland_icon_in(&root, "keys", &png);
    assert_eq!(std::fs::read_to_string(&written).unwrap(), keys);
    let _ = std::fs::remove_dir_all(&root);
}

/// The desktop-entry stub the hotkey portal needs: written once with
/// `NoDisplay`, and an existing file — the app's own, or the user's — is
/// never overwritten.
#[test]
fn a_desktop_entry_stub_never_overwrites() {
    let home = std::env::temp_dir().join(format!("rinch-desktop-stub-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let exe = std::path::Path::new("/opt/My App/bin/notes");
    let written = write_desktop_entry_stub(&home, "com.example.notes", exe).unwrap();
    let path = home.join("applications/com.example.notes.desktop");
    assert_eq!(written.as_deref(), Some(path.as_path()));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.starts_with("[Desktop Entry]\nType=Application\n"),
        "{text}"
    );
    assert!(
        text.contains("NoDisplay=true\n") && text.contains("Exec=\"/opt/My App/bin/notes\"\n"),
        "{text}"
    );

    std::fs::write(&path, "[Desktop Entry]\nName=Mine\n").unwrap();
    assert_eq!(
        write_desktop_entry_stub(&home, "com.example.notes", exe),
        Ok(None)
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[Desktop Entry]\nName=Mine\n"
    );
    assert!(write_desktop_entry_stub(&home, "a/b", exe).is_err());
    let _ = std::fs::remove_dir_all(&home);
}

/// A user data directory `home` and a system one `sys` under `root`, searched
/// in that order, with a packaged entry for each of `packaged` in `sys`.
fn dirs_with_packaged(root: &Path, packaged: &[&str]) -> DataDirs {
    let (home, sys) = (root.join("home"), root.join("sys"));
    std::fs::create_dir_all(home.join("applications")).unwrap();
    std::fs::create_dir_all(sys.join("applications")).unwrap();
    for id in packaged {
        std::fs::write(
            sys.join(format!("applications/{id}.desktop")),
            format!("[Desktop Entry]\nType=Application\nName={id}\nExec=/usr/bin/{id}\n"),
        )
        .unwrap();
    }
    DataDirs {
        home: Some(home),
        system: vec![root.join("absent"), sys],
    }
}

/// A packaged launcher in a system directory is never shadowed: no stub is
/// written for an app id one of them has, and a stub written earlier — the
/// hotkey stub and the icon stub alike — is removed with its icon (#3412).
#[test]
fn a_packaged_entry_retires_the_stub_rinch_wrote() {
    let root = scratch("retire");
    let dirs = dirs_with_packaged(&root, &["com.example.notes", "com.example.paint"]);
    let home = dirs.home.clone().unwrap();
    let exe = Path::new("/bin/notes");

    // Written while the app ran from source, before the package came.
    let unpackaged = DataDirs {
        system: vec![],
        ..dirs.clone()
    };
    let hotkey_stub = ensure_desktop_entry_in(&unpackaged, "com.example.notes", exe)
        .unwrap()
        .unwrap();
    install_wayland_icon_in(&home, "com.example.paint", &tiny_png());
    let icon_stub = home.join("applications/com.example.paint.desktop");
    let icon = home.join("rinch/icons/com.example.paint.png");
    assert!(hotkey_stub.exists() && icon_stub.exists() && icon.exists());

    // The hotkey path steps aside and removes its stub...
    assert_eq!(
        ensure_desktop_entry_in(&dirs, "com.example.notes", exe),
        Ok(None)
    );
    assert!(!hotkey_stub.exists());
    // ...and so does the start-up pass, for the icon stub and its icon.
    assert!(retire_shadowing_stub_in(&dirs, "com.example.paint"));
    assert!(!icon_stub.exists() && !icon.exists());
    // Installing the icon again writes nothing while the package is there.
    install_wayland_icon_with(&dirs, "com.example.paint", &tiny_png());
    assert!(!icon_stub.exists() && !icon.exists());

    // Positive control: an id no system directory has keeps its stub, and
    // gets one written.
    let other = ensure_desktop_entry_in(&dirs, "com.example.other", exe)
        .unwrap()
        .unwrap();
    assert!(!retire_shadowing_stub_in(&dirs, "com.example.other"));
    assert!(other.exists());
    let _ = std::fs::remove_dir_all(&root);
}

/// The icon stub rinch wrote before the marker existed is retired too, but
/// only byte for byte as rinch wrote it.
#[test]
fn a_packaged_entry_retires_a_stub_from_before_the_marker() {
    let root = scratch("retire-old");
    let dirs = dirs_with_packaged(&root, &["notes"]);
    let home = dirs.home.clone().unwrap();
    let icon = home.join("rinch/icons/notes.png");
    std::fs::create_dir_all(icon.parent().unwrap()).unwrap();
    std::fs::write(&icon, tiny_png()).unwrap();
    let entry = home.join("applications/notes.desktop");
    std::fs::write(
        &entry,
        format!(
            "[Desktop Entry]\nType=Application\nName=notes\nIcon={}\nNoDisplay=true\n",
            icon.display()
        ),
    )
    .unwrap();
    assert!(retire_shadowing_stub_in(&dirs, "notes"));
    assert!(!entry.exists() && !icon.exists());
    let _ = std::fs::remove_dir_all(&root);
}

/// An entry rinch did not write is never removed, whatever a system
/// directory holds: the app's own launcher, one the user hid through a menu
/// editor, and a hand-written hidden entry with no `Exec=` all stay byte for
/// byte, and so does the icon such an entry may name.
#[test]
fn a_packaged_entry_never_removes_a_users_entry() {
    let root = scratch("keep-user");
    let ids = ["launcher", "hidden", "handmade"];
    let dirs = dirs_with_packaged(&root, &ids);
    let home = dirs.home.clone().unwrap();
    for (id, text) in [
        (
            "launcher",
            "[Desktop Entry]\nType=Application\nName=Notes\nExec=/opt/notes\n".to_string(),
        ),
        (
            "hidden",
            "[Desktop Entry]\nType=Application\nName=Notes\nExec=/opt/x\nNoDisplay=true\n"
                .to_string(),
        ),
        (
            "handmade",
            format!(
                "[Desktop Entry]\nType=Application\nName=Mine\nIcon={}\nNoDisplay=true\n",
                home.join("rinch/icons/handmade.png").display()
            ),
        ),
    ] {
        let entry = home.join(format!("applications/{id}.desktop"));
        std::fs::write(&entry, &text).unwrap();
        let icon = home.join(format!("rinch/icons/{id}.png"));
        std::fs::create_dir_all(icon.parent().unwrap()).unwrap();
        std::fs::write(&icon, tiny_png()).unwrap();
        assert!(retire_shadowing_stub_in(&dirs, id), "{id}");
        assert_eq!(std::fs::read_to_string(&entry).unwrap(), text, "{id}");
        assert!(icon.exists(), "{id}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// The user's own directory seen again through `XDG_DATA_DIRS` (listed
/// there, or linked from it), or a system directory holding a stub of
/// rinch's, is no packaged entry: the stub is kept, and rinch goes on
/// writing it.
#[test]
fn the_users_own_stub_is_not_a_packaged_entry() {
    let root = scratch("self");
    let home = root.join("home");
    let exe = Path::new("/bin/notes");
    let linked = root.join("linked");
    std::os::unix::fs::symlink(&home, &linked).unwrap();
    let copy = root.join("copy");
    for system in [vec![home.clone()], vec![linked.clone()], vec![copy.clone()]] {
        let dirs = DataDirs {
            home: Some(home.clone()),
            system,
        };
        let stub = ensure_desktop_entry_in(&dirs, "notes", exe).unwrap();
        let stub = stub.unwrap_or_else(|| home.join("applications/notes.desktop"));
        std::fs::create_dir_all(copy.join("applications")).unwrap();
        std::fs::copy(&stub, copy.join("applications/notes.desktop")).unwrap();
        assert!(!retire_shadowing_stub_in(&dirs, "notes"), "{dirs:?}");
        assert!(stub.exists(), "{dirs:?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// The directories follow the XDG Base Directory specification: an unset
/// or empty variable takes its default, a relative path is ignored, and the
/// system directories keep their order.
#[test]
fn the_data_directories_follow_the_xdg_specification() {
    fn os(s: &str) -> Option<&OsStr> {
        Some(OsStr::new(s))
    }
    let defaults = vec![
        PathBuf::from("/usr/local/share"),
        PathBuf::from("/usr/share"),
    ];
    let d = DataDirs::from_values(os("/xdg/data"), os("/home/u"), None);
    assert_eq!(d.home, Some(PathBuf::from("/xdg/data")));
    assert_eq!(d.system, defaults);
    for data_home in [None, os(""), os("relative/data")] {
        let d = DataDirs::from_values(data_home, os("/home/u"), os(""));
        assert_eq!(d.home, Some(PathBuf::from("/home/u/.local/share")));
        assert_eq!(d.system, defaults);
    }
    assert_eq!(DataDirs::from_values(os(""), None, None).home, None);
    assert_eq!(DataDirs::from_values(None, os("rel"), None).home, None);
    let d = DataDirs::from_values(None, os("/h"), os("/opt/a::rel/b:/usr/share"));
    assert_eq!(
        d.system,
        vec![PathBuf::from("/opt/a"), PathBuf::from("/usr/share")]
    );
}

/// The global-hotkeys stub from before the marker (#1530 until #1641)
/// carried only `X-Rinch-Generated=global-hotkeys`: it is rinch's, and goes.
#[test]
fn a_packaged_entry_retires_a_hotkey_stub_from_before_the_marker() {
    let root = scratch("retire-old-keys");
    let dirs = dirs_with_packaged(&root, &["keys"]);
    let entry = dirs
        .home
        .as_deref()
        .unwrap()
        .join("applications/keys.desktop");
    std::fs::write(
        &entry,
        "[Desktop Entry]\nType=Application\nName=keys\nExec=\"/opt/keys\"\nNoDisplay=true\n\
         X-Rinch-Generated=global-hotkeys\n",
    )
    .unwrap();
    assert!(retire_shadowing_stub_in(&dirs, "keys"));
    assert!(!entry.exists());
    let _ = std::fs::remove_dir_all(&root);
}

/// A packaged entry in a vendor subdirectory counts: by the desktop entry
/// specification `applications/acme/notes.desktop` has the id `acme-notes`.
#[test]
fn a_packaged_entry_in_a_subdirectory_counts() {
    assert_eq!(
        entry_paths_for("acme-notes"),
        [
            "applications/acme-notes.desktop",
            "applications/acme/notes.desktop"
        ]
    );
    assert_eq!(entry_paths_for("a-b-c").len(), 4);
    assert_eq!(
        entry_paths_for("-a--b-"),
        [
            "applications/-a--b-.desktop",
            "applications/-a/-b-.desktop",
            "applications/-a-/b-.desktop"
        ]
    );
    assert_eq!(entry_paths_for("x-x-x-x-x-x-x-x-x").len(), 256);
    assert_eq!(entry_paths_for("x-x-x-x-x-x-x-x-x-x").len(), 1);
    let root = scratch("vendor");
    let dirs = dirs_with_packaged(&root, &[]);
    let vendor = dirs.system[1].join("applications/acme");
    std::fs::create_dir_all(&vendor).unwrap();
    std::fs::write(vendor.join("notes.desktop"), "[Desktop Entry]\nExec=/x\n").unwrap();
    let unpackaged = DataDirs {
        system: vec![],
        ..dirs.clone()
    };
    let stub = ensure_desktop_entry_in(&unpackaged, "acme-notes", Path::new("/x"))
        .unwrap()
        .unwrap();
    assert!(retire_shadowing_stub_in(&dirs, "acme-notes"));
    assert!(!stub.exists());
    let _ = std::fs::remove_dir_all(&root);
}
