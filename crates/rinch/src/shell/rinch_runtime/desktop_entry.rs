//! The `.desktop` entry and icon rinch writes for an app on Linux, and when it
//! takes them away again.
//!
//! Two services need the desktop to know the app by its `app_id`: a Wayland
//! compositor finds a window's taskbar icon through the entry of that name
//! ([`install_wayland_icon`]), and the global-shortcuts portal accepts only an
//! app id with an installed entry ([`ensure_desktop_entry`]). When the app has
//! none, rinch writes a hidden **stub** (`NoDisplay=true`, marked
//! [`RINCH_STUB_MARKER`]) in `$XDG_DATA_HOME/applications`.
//!
//! That directory comes first in the XDG search order, so a stub left there
//! after the app is installed from a package hides the packaged entry of the
//! same name: the app leaves the menu (the stub is `NoDisplay`) and
//! `gtk-launch` fails (the icon stub has no `Exec=`). So whenever a packaged
//! entry exists, rinch removes its own stub and icon ([`retire_shadowing_stub`],
//! run when the app starts, #3412). It never removes a file it did not write.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

/// The key every `.desktop` stub rinch writes carries (the icon stub and the
/// global-hotkeys stub): an entry with it is rinch's own to rewrite or remove.
const RINCH_STUB_MARKER: &str = "X-Rinch-Stub=true";

/// The XDG base directories a desktop searches for entries, in order: the
/// user's data directory, then the system ones.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DataDirs {
    /// `$XDG_DATA_HOME`, else `$HOME/.local/share`; `None` with neither.
    home: Option<PathBuf>,
    /// `$XDG_DATA_DIRS`, else `/usr/local/share:/usr/share`.
    system: Vec<PathBuf>,
}

impl DataDirs {
    /// The directories this process's environment names.
    fn from_env() -> Self {
        Self::from_values(
            std::env::var_os("XDG_DATA_HOME").as_deref(),
            std::env::var_os("HOME").as_deref(),
            std::env::var_os("XDG_DATA_DIRS").as_deref(),
        )
    }

    /// The directories these variables name, by the XDG Base Directory
    /// specification: an unset or empty variable takes its default, and a
    /// relative path is invalid and ignored (an empty `XDG_DATA_HOME` used to
    /// put the stub under the working directory). Read as `OsStr`, so a
    /// non-UTF-8 directory is kept.
    fn from_values(
        data_home: Option<&OsStr>,
        home: Option<&OsStr>,
        data_dirs: Option<&OsStr>,
    ) -> Self {
        let absolute = |p: &OsStr| Some(PathBuf::from(p)).filter(|p| p.is_absolute());
        let home = data_home
            .and_then(absolute)
            .or_else(|| home.and_then(absolute).map(|h| h.join(".local/share")));
        let data_dirs = data_dirs
            .filter(|d| !d.is_empty())
            .unwrap_or(OsStr::new("/usr/local/share:/usr/share"));
        let system = std::env::split_paths(data_dirs)
            .filter(|p| p.is_absolute())
            .collect();
        Self { home, system }
    }

    /// The user's entry for `app_id`: where rinch writes its stub.
    fn user_entry(&self, app_id: &str) -> Option<PathBuf> {
        self.home.as_deref().map(|h| user_entry_in(h, app_id))
    }

    /// The first entry for `app_id` in a system directory that is the app's
    /// own (packaged) launcher: not the user's file seen again through a
    /// system directory that names the user's (`XDG_DATA_DIRS` may list
    /// `XDG_DATA_HOME`, or a link to it), and not a stub rinch wrote.
    fn packaged_entry(&self, app_id: &str) -> Option<PathBuf> {
        let rels = entry_paths_for(app_id);
        let user = self.user_entry(app_id);
        self.system
            .iter()
            .flat_map(|dir| rels.iter().map(move |rel| dir.join(rel)))
            .filter(|p| p.is_file())
            .filter(|p| !user.as_deref().is_some_and(|u| same_file(p, u)))
            .find(|p| !std::fs::read_to_string(p).is_ok_and(|t| carries_rinch_key(&t)))
    }
}

/// The paths, relative to a data directory, an entry with desktop file id
/// `app_id` may have. The desktop entry specification makes the id of
/// `applications/vendor/app.desktop` `vendor-app`, so each `-` of the id may
/// stand for a directory separator: `applications/{app_id}.desktop` first,
/// then every such spelling. Past 8 dashes only the flat path is tried (2^n
/// spellings), which no real id reaches.
fn entry_paths_for(app_id: &str) -> Vec<String> {
    let dashes: Vec<usize> = app_id.match_indices('-').map(|(i, _)| i).collect();
    if dashes.len() > 8 {
        return vec![format!("applications/{app_id}.desktop")];
    }
    (0u32..1 << dashes.len())
        .map(|mask| {
            let mut id = app_id.as_bytes().to_vec();
            for (bit, &at) in dashes.iter().enumerate() {
                if mask & (1 << bit) != 0 {
                    id[at] = b'/';
                }
            }
            // Only ASCII '-' bytes were replaced, by ASCII '/'.
            String::from_utf8_lossy(&id).into_owned()
        })
        // A directory name is never empty: `a--b` is not `a/b`.
        .filter(|id| !id.starts_with('/') && !id.ends_with('/') && !id.contains("//"))
        .map(|id| format!("applications/{id}.desktop"))
        .collect()
}

/// `{data_home}/applications/{app_id}.desktop`.
fn user_entry_in(data_home: &Path, app_id: &str) -> PathBuf {
    data_home.join(format!("applications/{app_id}.desktop"))
}

/// `{data_home}/rinch/icons/{app_id}.png`: the icon the icon stub names.
fn icon_path_in(data_home: &Path, app_id: &str) -> PathBuf {
    data_home.join(format!("rinch/icons/{app_id}.png"))
}

/// Whether `a` and `b` are one file (one device and inode), however reached.
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

fn has_line(text: &str, line: &str) -> bool {
    text.lines().any(|l| l.trim() == line)
}

/// Remove the stub rinch wrote for `app_id`, and its icon, when a packaged
/// entry of that name exists — the stub would otherwise shadow it. Run once
/// as the app starts, before any window; [`install_wayland_icon`] and
/// [`ensure_desktop_entry`] also step aside for a packaged entry.
pub(crate) fn retire_shadowing_stub(app_id: &str) {
    retire_shadowing_stub_in(&DataDirs::from_env(), app_id);
}

/// [`retire_shadowing_stub`] against explicit directories. Answers whether a
/// packaged entry exists (and so whether a stub may be written).
fn retire_shadowing_stub_in(dirs: &DataDirs, app_id: &str) -> bool {
    let Some(packaged) = dirs.packaged_entry(app_id) else {
        return false;
    };
    if let Some(home) = &dirs.home {
        retire_stub(home, app_id, &packaged);
    }
    true
}

/// Remove `app_id`'s stub and icon from `data_home`. Only a file rinch wrote
/// goes ([`written_by_rinch`]); an entry of the user's or the app's own
/// installer stays, with the icon, which such an entry may name.
fn retire_stub(data_home: &Path, app_id: &str, packaged: &Path) {
    let entry = user_entry_in(data_home, app_id);
    let icon = icon_path_in(data_home, app_id);
    let ours = match std::fs::read_to_string(&entry) {
        Ok(text) => written_by_rinch(&text, app_id, &icon),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => return,
    };
    if ours {
        match std::fs::remove_file(&entry) {
            Ok(()) => tracing::info!(
                "removed {}: it shadowed the packaged {}",
                entry.display(),
                packaged.display()
            ),
            Err(e) => {
                tracing::warn!("could not remove {}: {e}", entry.display());
                return;
            }
        }
    } else if entry.exists() {
        return;
    }
    // rinch's own directory: nothing else writes there.
    let _ = std::fs::remove_file(&icon);
}

/// Whether an entry carries a key only rinch writes: [`RINCH_STUB_MARKER`],
/// or `X-Rinch-Generated=`, which the global-hotkeys stub carried alone
/// before the marker existed (#1530, until #1641).
fn carries_rinch_key(text: &str) -> bool {
    has_line(text, RINCH_STUB_MARKER)
        || text
            .lines()
            .any(|l| l.trim_start().starts_with("X-Rinch-Generated="))
}

/// Whether `text`, the user's entry for `app_id`, is a stub rinch wrote: it
/// carries a key only rinch writes ([`carries_rinch_key`]), or it is byte for
/// byte the icon stub rinch wrote before the marker existed (#1641). A
/// looser test would take a launcher the user hid through a menu editor
/// (`NoDisplay=true`) for ours.
fn written_by_rinch(text: &str, app_id: &str, icon: &Path) -> bool {
    carries_rinch_key(text)
        || text
            == format!(
                "[Desktop Entry]\nType=Application\nName={app_id}\nIcon={}\nNoDisplay=true\n",
                icon.display()
            )
}

/// Write the icon PNG to a data directory and create a `.desktop` file so Wayland
/// compositors can display the icon in the taskbar via `app_id` matching.
///
/// Nothing is written when the app has a packaged launcher: that entry
/// supplies the taskbar icon (by `app_id` / `StartupWMClass`), and a stub of
/// the same name would shadow it; one written earlier is removed instead.
pub(crate) fn install_wayland_icon(app_id: &str, png_data: &[u8]) {
    install_wayland_icon_with(&DataDirs::from_env(), app_id, png_data);
}

/// [`install_wayland_icon`] against explicit directories.
fn install_wayland_icon_with(dirs: &DataDirs, app_id: &str, png_data: &[u8]) {
    if retire_shadowing_stub_in(dirs, app_id) {
        return;
    }
    if let Some(home) = &dirs.home {
        install_wayland_icon_in(home, app_id, png_data);
    }
}

/// [`install_wayland_icon`]'s writes, against an explicit data directory.
fn install_wayland_icon_in(data_home: &Path, app_id: &str, png_data: &[u8]) {
    // Decode and resize icon to 256x256 for desktop integration
    let icon_path = icon_path_in(data_home, app_id);
    if icon_path
        .parent()
        .is_some_and(|dir| std::fs::create_dir_all(dir).is_err())
    {
        return;
    }
    let resized_png = match super::app_identity::resize_png_icon(png_data, 256) {
        Ok(data) => data,
        Err(e) => {
            tracing::warn!("Failed to resize icon: {}", e);
            return;
        }
    };
    if std::fs::write(&icon_path, &resized_png).is_err() {
        return;
    }

    // Write .desktop file with absolute icon path (most reliable across compositors)
    let desktop_path = user_entry_in(data_home, app_id);
    if desktop_path
        .parent()
        .is_some_and(|dir| std::fs::create_dir_all(dir).is_err())
    {
        return;
    }
    // An entry there that is not a stub is the app's own launcher (an installer
    // that writes to the user's data directory, as an app that updates itself
    // must): replacing it with a NoDisplay stub took the app out of the
    // application menu on every start. That entry names the icon itself.
    let Some(carried) = icon_stub_carries(&desktop_path) else {
        return;
    };
    let desktop_content = format!(
        "[Desktop Entry]\nType=Application\nName={app_id}\nIcon={}\nNoDisplay=true\n\
         {carried}{RINCH_STUB_MARKER}\n",
        icon_path.display()
    );
    let _ = std::fs::write(&desktop_path, desktop_content);
}

/// Whether [`install_wayland_icon`] may write its stub at `path`, and the
/// lines of the entry there it must keep: `Some("")` when nothing is there,
/// `Some(lines)` for a stub rinch wrote — one carrying [`RINCH_STUB_MARKER`],
/// whose `Exec=` and `X-Rinch-Generated=` lines are kept (the global-hotkeys
/// stub's `Exec=` is what the portal needs), or an icon stub from before the
/// marker (`NoDisplay=true` and no `Exec=`). `None` for anything else: the
/// app's own launcher, or one the user hid through a menu editor, which
/// carries `NoDisplay=true` beside its own `Exec=` and no marker.
fn icon_stub_carries(path: &Path) -> Option<String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(String::new()),
        Err(_) => return None,
    };
    let marked = has_line(&text, RINCH_STUB_MARKER);
    let old_icon_stub = has_line(&text, "NoDisplay=true")
        && !text.lines().any(|l| l.trim_start().starts_with("Exec="));
    if !marked && !old_icon_stub {
        return None;
    }
    Some(
        text.lines()
            .map(str::trim)
            .filter(|l| l.starts_with("Exec=") || l.starts_with("X-Rinch-Generated="))
            .map(|l| format!("{l}\n"))
            .collect(),
    )
}

/// Write a minimal `NoDisplay` desktop entry for `app_id` in the user's
/// applications directory, unless one exists there or a packaged one exists
/// in a system directory — never shadowing a packaged launcher (a stub
/// written earlier is removed instead), never overwriting a file.
///
/// For a service that the desktop accepts only from an application with an
/// installed entry: the Wayland global-shortcuts portal (`crate::hotkey`)
/// refuses `Registry.Register` with "App info not found" otherwise. Answers
/// the path written, `Ok(None)` when an entry already existed.
#[cfg_attr(not(feature = "global-hotkeys"), allow(dead_code))]
pub(crate) fn ensure_desktop_entry(app_id: &str) -> Result<Option<PathBuf>, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    ensure_desktop_entry_in(&DataDirs::from_env(), app_id, &exe)
}

/// [`ensure_desktop_entry`] against explicit directories.
#[cfg_attr(not(feature = "global-hotkeys"), allow(dead_code))]
fn ensure_desktop_entry_in(
    dirs: &DataDirs,
    app_id: &str,
    exe: &Path,
) -> Result<Option<PathBuf>, String> {
    if retire_shadowing_stub_in(dirs, app_id) {
        return Ok(None);
    }
    let home = dirs
        .home
        .as_deref()
        .ok_or("neither XDG_DATA_HOME nor HOME names an absolute directory")?;
    write_desktop_entry_stub(home, app_id, exe)
}

/// [`ensure_desktop_entry`]'s write, against an explicit data directory.
#[cfg_attr(not(feature = "global-hotkeys"), allow(dead_code))]
fn write_desktop_entry_stub(
    data_home: &Path,
    app_id: &str,
    exe: &Path,
) -> Result<Option<PathBuf>, String> {
    if app_id.is_empty() || app_id.contains(['/', '\n']) {
        return Err(format!("{app_id:?} is not a usable app id"));
    }
    let path = user_entry_in(data_home, app_id);
    if path.exists() {
        return Ok(None);
    }
    let dir = data_home.join("applications");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // Exec is required for Type=Application; quoted per the desktop entry
    // specification, with its reserved characters escaped.
    let exec = exe
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('`', "\\`")
        .replace('$', "\\$");
    let content = format!(
        "[Desktop Entry]\nType=Application\nName={app_id}\nExec=\"{exec}\"\nNoDisplay=true\n\
         X-Rinch-Generated=global-hotkeys\n{RINCH_STUB_MARKER}\n"
    );
    // `create_new`: a file that appeared since the check is not overwritten.
    use std::io::Write;
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(mut f) => f
            .write_all(content.as_bytes())
            .map(|()| Some(path.clone()))
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}
