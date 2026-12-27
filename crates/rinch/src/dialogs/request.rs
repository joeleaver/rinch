//! What a file dialog asks for, as plain data (#3146).
//!
//! The builders (`OpenFileDialog`, `SaveFileDialog`, `FolderDialog`,
//! `file::FilePicker`) fill a [`Request`]. It is `Send`, unlike rfd's own
//! builders (which may hold a parent's raw handle), so a request can travel to
//! the desktop runtime, which knows the window to parent it to, and be made
//! into an rfd dialog there.

use std::path::PathBuf;

/// Which dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileDialogKind {
    /// Open one file.
    PickFile,
    /// Open several files.
    PickFiles,
    /// Choose where to save a file.
    SaveFile,
    /// Choose one folder.
    PickFolder,
    /// Choose several folders.
    PickFolders,
}

/// A file dialog's settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Request {
    pub(crate) kind: FileDialogKind,
    pub(crate) title: Option<String>,
    pub(crate) directory: Option<PathBuf>,
    pub(crate) file_name: Option<String>,
    /// `(name, extensions)`, extensions without the dot.
    pub(crate) filters: Vec<(String, Vec<String>)>,
}

/// What a dialog answered: the paths chosen (one for the single-choice
/// kinds), or `None` when it was cancelled or could not be shown.
pub(crate) type Answer = Option<Vec<PathBuf>>;

impl Request {
    pub(crate) fn new(kind: FileDialogKind) -> Self {
        Self {
            kind,
            title: None,
            directory: None,
            file_name: None,
            filters: Vec::new(),
        }
    }

    pub(crate) fn add_filter(&mut self, name: impl Into<String>, extensions: &[&str]) {
        self.filters.push((
            name.into(),
            extensions.iter().map(|e| e.to_string()).collect(),
        ));
    }

    /// The blocking rfd dialog for this request, unparented.
    pub(crate) fn to_rfd(&self) -> rfd::FileDialog {
        let mut dialog = rfd::FileDialog::new();
        if let Some(title) = &self.title {
            dialog = dialog.set_title(title);
        }
        if let Some(directory) = &self.directory {
            dialog = dialog.set_directory(directory);
        }
        if let Some(name) = &self.file_name {
            dialog = dialog.set_file_name(name);
        }
        for (name, extensions) in &self.filters {
            dialog = dialog.add_filter(name, extensions);
        }
        dialog
    }

    /// The asynchronous rfd dialog for this request, unparented.
    pub(crate) fn to_rfd_async(&self) -> rfd::AsyncFileDialog {
        let mut dialog = rfd::AsyncFileDialog::new();
        if let Some(title) = &self.title {
            dialog = dialog.set_title(title);
        }
        if let Some(directory) = &self.directory {
            dialog = dialog.set_directory(directory);
        }
        if let Some(name) = &self.file_name {
            dialog = dialog.set_file_name(name);
        }
        for (name, extensions) in &self.filters {
            dialog = dialog.add_filter(name, extensions);
        }
        dialog
    }

    /// Show the dialog and block the calling thread until it closes
    /// ([`super::blocking`]). The synchronous builders' path.
    pub(crate) fn run_blocking(&self) -> Answer {
        let request = self.clone();
        super::blocking::show(move || {
            let dialog = request.to_rfd();
            match request.kind {
                FileDialogKind::PickFile => dialog.pick_file().map(|p| vec![p]),
                FileDialogKind::PickFiles => dialog.pick_files(),
                FileDialogKind::SaveFile => dialog.save_file().map(|p| vec![p]),
                FileDialogKind::PickFolder => dialog.pick_folder().map(|p| vec![p]),
                FileDialogKind::PickFolders => dialog.pick_folders(),
            }
        })
        .flatten()
    }
}
