//! The parts of iOS's file dialogs that need no UIKit: what a filter asks for,
//! the one dialog there may be, and the temporary files on either side of it.
//! Built for iOS, and for the tests of every platform.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// The extensions the filters name together, without dots; empty for any file
/// (no filter, or one naming `*`).
pub(super) fn extensions(filters: &[(String, Vec<String>)]) -> Vec<String> {
    let mut wanted: Vec<String> = Vec::new();
    for extension in filters.iter().flat_map(|(_, extensions)| extensions) {
        let extension = extension.trim_start_matches('.').to_lowercase();
        if extension == "*" {
            return Vec::new();
        }
        if !extension.is_empty() && !wanted.contains(&extension) {
            wanted.push(extension);
        }
    }
    wanted
}

/// Held by the one dialog there may be, from the asking to the answer.
pub(super) struct Up(());

static UP: AtomicBool = AtomicBool::new(false);

impl Up {
    pub(super) fn claim() -> Option<Self> {
        // Made only when it is claimed: one made and dropped would release it.
        (!UP.swap(true, Ordering::AcqRel)).then(|| Self(()))
    }
}

impl Drop for Up {
    fn drop(&mut self) {
        UP.store(false, Ordering::Release);
    }
}

/// `name` as one path component: the name the user is offered.
fn component(name: &str) -> String {
    let name: String = name
        .trim()
        .chars()
        .map(|c| if matches!(c, '/' | '\0') { '-' } else { c })
        .collect();
    match name.as_str() {
        // ci-reads: not a read: a name that is refused.
        "" | "." | ".." => "Untitled".into(),
        _ => name,
    }
}

/// A file to export, in a folder of its own so that it can bear exactly the
/// suggested name. The folder goes when this drops.
pub(super) struct ExportFile {
    folder: PathBuf,
    path: PathBuf,
}

impl ExportFile {
    pub(super) fn write(name: &str, bytes: &[u8]) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let folder = std::env::temp_dir().join(format!(
            "rinch-export-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&folder)?;
        // Made first, so that a write that fails takes the folder with it.
        let file = Self {
            path: folder.join(component(name)),
            folder,
        };
        std::fs::write(&file.path, bytes)?;
        Ok(file)
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ExportFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// A picked file's copy, which is the app's to delete: it goes when this drops.
#[derive(Debug)]
pub(super) struct PickedCopy(pub(super) PathBuf);

impl Drop for PickedCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter(extensions: &[&str]) -> (String, Vec<String>) {
        let extensions = extensions.iter().map(|e| e.to_string()).collect();
        ("Files".into(), extensions)
    }

    #[test]
    fn filters_are_one_list_of_extensions() {
        assert!(extensions(&[]).is_empty());
        assert_eq!(
            extensions(&[filter(&["PDF", ".zip"]), filter(&["pdf", ""])]),
            ["pdf", "zip"]
        );
        // "All files" beside a narrower filter: any file.
        assert!(extensions(&[filter(&["pdf"]), filter(&["*"])]).is_empty());
    }

    #[test]
    fn one_dialog_is_up_until_it_answers_however_often_another_is_asked_for() {
        let up = Up::claim().expect("none is up");
        assert!(Up::claim().is_none());
        assert!(Up::claim().is_none());
        drop(up);
        assert!(Up::claim().is_some());
    }

    #[test]
    fn a_suggested_name_is_one_component() {
        assert_eq!(component("set list.zip"), "set list.zip");
        assert_eq!(component("AC/DC.pdf"), "AC-DC.pdf");
        // ci-reads: not a read: a name that is refused.
        assert_eq!(component("../up"), "..-up");
        // ci-reads: not a read: a name that is refused.
        for none in ["", "  ", ".", ".."] {
            assert_eq!(component(none), "Untitled");
        }
    }

    #[test]
    fn an_exported_file_bears_its_name_and_goes_with_its_folder() {
        let one = ExportFile::write("a.txt", b"one").unwrap();
        let two = ExportFile::write("a.txt", b"two").unwrap();
        assert_eq!(one.path().file_name().unwrap(), "a.txt");
        assert_eq!(std::fs::read(one.path()).unwrap(), b"one");
        assert_eq!(std::fs::read(two.path()).unwrap(), b"two");
        let folder = one.folder.clone();
        drop(one);
        assert!(!folder.exists());
        assert!(two.path().exists());
    }

    #[test]
    fn a_name_that_cannot_be_written_is_an_error() {
        assert!(ExportFile::write(&"x".repeat(4096), b"").is_err());
    }

    #[test]
    fn a_picked_copy_is_deleted_with_its_last_owner() {
        let source = ExportFile::write("picked.txt", b"x").unwrap();
        let copy = PickedCopy(source.path().to_path_buf());
        assert!(source.path().exists());
        drop(copy);
        assert!(!source.path().exists());
    }
}
