//! File dialogs (open, save, folder) and message dialogs (alert, confirm).
//!
//! Natively both use the `rfd` crate and need the `file-dialogs` feature.
//! **In the browser** (wasm32) only the message dialogs exist (#1773), with or
//! without that feature (#1821): [`message`] with [`MessageDialogBuilder::show`],
//! [`confirm`](MessageDialogBuilder::confirm) and [`ask`](MessageDialogBuilder::ask)
//! are the page's own `window.alert` / `window.confirm`, synchronous as they are
//! natively, so the same call compiles and behaves alike on both targets. The
//! browser draws no title (it is written as the message's first line), no level,
//! and labels `ask`'s buttons OK / Cancel. The file and folder pickers are
//! native-only: a browser picker is asynchronous and gives no path.
//!
//! **On iOS** this module is absent: an app there gets copies of files and no
//! paths. [`file::FilePicker`](crate::file::FilePicker) and
//! [`file::save_bytes`](crate::file::save_bytes) are on every native platform,
//! iOS included, with the same feature.
//!
//! On Linux and the BSDs every dialog runs inside a tokio runtime of rinch's
//! own, so the portal backend works whichever mode zbus ends up in for the
//! app's build (#1526, `portal_runtime`).
//!
//! # Asynchronous dialogs
//!
//! Each file and folder dialog has two forms. The `*_async` ones
//! ([`OpenFileDialog::pick_file_async`], [`SaveFileDialog::save_async`],
//! [`FolderDialog::pick_async`], …) show the dialog **now** and return a future
//! of its answer, and the event loop keeps running while it is up: every window
//! paints, animates and runs its timers (#3146). In an app, the dialog is
//! parented to the window whose code opened it, and that window ignores input
//! until the dialog closes (on macOS it is a sheet on that window). Use them
//! from event handlers and other UI code, awaited in
//! [`spawn_local`](crate::task::spawn_local).
//!
//! The plain forms ([`OpenFileDialog::pick_file`], [`SaveFileDialog::save`],
//! [`FolderDialog::pick`], …) block the calling thread until the dialog closes,
//! with no parent. Called from UI code they freeze the app until then; they
//! are for code with no event loop to keep running (a command-line tool, setup
//! before [`App::run`](crate::App::run)).
//!
//! A future dropped before its dialog closes (its component unmounted, its
//! task aborted) drops the answer: a native dialog cannot be closed from the
//! app, so it stays up until the user closes it, and its window ignores input
//! until then. Spawn the task under
//! [`unowned`](rinch_core::reactive::unowned) to keep the answer whatever
//! becomes of the component. In tests, a [`TestApp`](crate::testing::TestApp)
//! takes the dialogs its app opens, to be answered by the test; none is shown.
//!
//! # Example
//!
//! ```ignore
//! use rinch::dialogs::{open_file, save_file, pick_folder};
//! use rinch::task::spawn_local;
//!
//! // From an event handler: the window keeps painting while the dialog is up.
//! onclick: move || {
//!     let picked = open_file()
//!         .add_filter("Images", &["png", "jpg", "gif"])
//!         .add_filter("All Files", &["*"])
//!         .pick_file_async();
//!     spawn_local(async move {
//!         if let Some(path) = picked.await {
//!             println!("Selected: {}", path.display());
//!         }
//!     });
//! }
//!
//! // Blocking, where nothing else needs to run meanwhile.
//! if let Some(path) = save_file()
//!     .set_file_name("document.txt")
//!     .add_filter("Text Files", &["txt"])
//!     .save()
//! {
//!     println!("Save to: {}", path.display());
//! }
//!
//! if let Some(path) = pick_folder().pick() {
//!     println!("Folder: {}", path.display());
//! }
//! ```

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use native::*;

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub(crate) mod blocking;

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub(crate) mod portal_runtime;

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub(crate) mod pending;

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub(crate) mod request;

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
mod native {
    use super::blocking;
    use super::pending;
    pub use super::request::FileDialogKind;
    use super::request::Request;
    use rfd::{MessageButtons, MessageDialogResult};
    use std::future::Future;
    use std::path::{Path, PathBuf};

    // Re-export MessageLevel for convenience
    pub use rfd::MessageLevel;

    /// Builder for opening files.
    ///
    /// Show it with [`pick_file_async`](Self::pick_file_async) /
    /// [`pick_files_async`](Self::pick_files_async) from UI code: the window
    /// keeps running while the dialog is up. [`pick_file`](Self::pick_file) /
    /// [`pick_files`](Self::pick_files) block the calling thread until it
    /// closes.
    ///
    /// # Example
    ///
    /// ```ignore
    /// use rinch::dialogs::open_file;
    ///
    /// onclick: move || {
    ///     let picked = open_file()
    ///         .set_title("Select an image")
    ///         .add_filter("Images", &["png", "jpg", "gif"])
    ///         .pick_file_async();
    ///     spawn_local(async move {
    ///         if let Some(path) = picked.await { /* … */ }
    ///     });
    /// }
    /// ```
    pub struct OpenFileDialog {
        request: Request,
    }

    impl OpenFileDialog {
        /// Create a new open file dialog.
        pub fn new() -> Self {
            Self {
                request: Request::new(FileDialogKind::PickFile),
            }
        }

        /// Set the dialog title.
        pub fn set_title(mut self, title: impl Into<String>) -> Self {
            self.request.title = Some(title.into());
            self
        }

        /// Set the starting directory.
        pub fn set_directory(mut self, path: impl AsRef<Path>) -> Self {
            self.request.directory = Some(path.as_ref().to_path_buf());
            self
        }

        /// Add a file filter (e.g., "Images", &["png", "jpg"]).
        pub fn add_filter(mut self, name: impl Into<String>, extensions: &[&str]) -> Self {
            self.request.add_filter(name, extensions);
            self
        }

        /// Show the dialog and pick a single file. **Blocks the calling
        /// thread** until it closes: called from UI code, the app's windows
        /// stop painting meanwhile. Use [`pick_file_async`](Self::pick_file_async)
        /// there.
        pub fn pick_file(mut self) -> Option<PathBuf> {
            self.request.kind = FileDialogKind::PickFile;
            single(self.request.run_blocking())
        }

        /// Show the dialog and pick multiple files. **Blocks the calling
        /// thread**, as [`pick_file`](Self::pick_file) does; see
        /// [`pick_files_async`](Self::pick_files_async).
        pub fn pick_files(mut self) -> Option<Vec<PathBuf>> {
            self.request.kind = FileDialogKind::PickFiles;
            self.request.run_blocking()
        }

        /// Show the dialog **now** and resolve to the file picked, `None` when
        /// it was cancelled. The event loop keeps running while it is up: the
        /// app paints, animates and runs its timers, and the window it was
        /// opened from ignores input until it closes. See the [module
        /// docs](super#asynchronous-dialogs).
        pub fn pick_file_async(mut self) -> impl Future<Output = Option<PathBuf>> + 'static {
            self.request.kind = FileDialogKind::PickFile;
            let pending = pending::start(self.request);
            async move { single(pending.await) }
        }

        /// [`pick_file_async`](Self::pick_file_async) for several files.
        pub fn pick_files_async(mut self) -> impl Future<Output = Option<Vec<PathBuf>>> + 'static {
            self.request.kind = FileDialogKind::PickFiles;
            pending::start(self.request)
        }
    }

    impl Default for OpenFileDialog {
        fn default() -> Self {
            Self::new()
        }
    }

    /// Builder for saving files.
    ///
    /// [`save_async`](Self::save_async) from UI code; [`save`](Self::save)
    /// blocks the calling thread.
    ///
    /// # Example
    ///
    /// ```ignore
    /// use rinch::dialogs::save_file;
    ///
    /// let path = save_file()
    ///     .set_title("Save document")
    ///     .set_file_name("untitled.txt")
    ///     .add_filter("Text Files", &["txt"])
    ///     .save_async();
    /// spawn_local(async move {
    ///     if let Some(path) = path.await { /* … */ }
    /// });
    /// ```
    pub struct SaveFileDialog {
        request: Request,
    }

    impl SaveFileDialog {
        /// Create a new save file dialog.
        pub fn new() -> Self {
            Self {
                request: Request::new(FileDialogKind::SaveFile),
            }
        }

        /// Set the dialog title.
        pub fn set_title(mut self, title: impl Into<String>) -> Self {
            self.request.title = Some(title.into());
            self
        }

        /// Set the starting directory.
        pub fn set_directory(mut self, path: impl AsRef<Path>) -> Self {
            self.request.directory = Some(path.as_ref().to_path_buf());
            self
        }

        /// Set the default file name.
        pub fn set_file_name(mut self, name: impl Into<String>) -> Self {
            self.request.file_name = Some(name.into());
            self
        }

        /// Add a file filter (e.g., "Text Files", &["txt"]).
        pub fn add_filter(mut self, name: impl Into<String>, extensions: &[&str]) -> Self {
            self.request.add_filter(name, extensions);
            self
        }

        /// Show the dialog and get the save path. **Blocks the calling
        /// thread** until it closes; from UI code use
        /// [`save_async`](Self::save_async).
        pub fn save(self) -> Option<PathBuf> {
            single(self.request.run_blocking())
        }

        /// Show the dialog **now** and resolve to the path to save to, `None`
        /// when it was cancelled, with the event loop running meanwhile (as
        /// [`OpenFileDialog::pick_file_async`]).
        pub fn save_async(self) -> impl Future<Output = Option<PathBuf>> + 'static {
            let pending = pending::start(self.request);
            async move { single(pending.await) }
        }
    }

    impl Default for SaveFileDialog {
        fn default() -> Self {
            Self::new()
        }
    }

    /// Builder for picking folders.
    ///
    /// [`pick_async`](Self::pick_async) from UI code; [`pick`](Self::pick)
    /// blocks the calling thread.
    ///
    /// # Example
    ///
    /// ```ignore
    /// use rinch::dialogs::pick_folder;
    ///
    /// let folder = pick_folder()
    ///     .set_title("Select output folder")
    ///     .set_directory("/home/user")
    ///     .pick_async();
    /// spawn_local(async move {
    ///     if let Some(path) = folder.await { /* … */ }
    /// });
    /// ```
    pub struct FolderDialog {
        request: Request,
    }

    impl FolderDialog {
        /// Create a new folder picker dialog.
        pub fn new() -> Self {
            Self {
                request: Request::new(FileDialogKind::PickFolder),
            }
        }

        /// Set the dialog title.
        pub fn set_title(mut self, title: impl Into<String>) -> Self {
            self.request.title = Some(title.into());
            self
        }

        /// Set the starting directory.
        pub fn set_directory(mut self, path: impl AsRef<Path>) -> Self {
            self.request.directory = Some(path.as_ref().to_path_buf());
            self
        }

        /// Show the dialog and pick a folder. **Blocks the calling thread**
        /// until it closes; from UI code use [`pick_async`](Self::pick_async).
        pub fn pick(mut self) -> Option<PathBuf> {
            self.request.kind = FileDialogKind::PickFolder;
            single(self.request.run_blocking())
        }

        /// Show the dialog and pick multiple folders. **Blocks the calling
        /// thread**; see [`pick_multiple_async`](Self::pick_multiple_async).
        pub fn pick_multiple(mut self) -> Option<Vec<PathBuf>> {
            self.request.kind = FileDialogKind::PickFolders;
            self.request.run_blocking()
        }

        /// Show the dialog **now** and resolve to the folder picked, `None`
        /// when it was cancelled, with the event loop running meanwhile (as
        /// [`OpenFileDialog::pick_file_async`]).
        pub fn pick_async(mut self) -> impl Future<Output = Option<PathBuf>> + 'static {
            self.request.kind = FileDialogKind::PickFolder;
            let pending = pending::start(self.request);
            async move { single(pending.await) }
        }

        /// [`pick_async`](Self::pick_async) for several folders.
        pub fn pick_multiple_async(
            mut self,
        ) -> impl Future<Output = Option<Vec<PathBuf>>> + 'static {
            self.request.kind = FileDialogKind::PickFolders;
            pending::start(self.request)
        }
    }

    impl Default for FolderDialog {
        fn default() -> Self {
            Self::new()
        }
    }

    /// The one path a single-choice dialog answers.
    fn single(answer: Option<Vec<PathBuf>>) -> Option<PathBuf> {
        answer.and_then(|paths| paths.into_iter().next())
    }

    /// Builder for message dialogs (alerts, confirmations).
    ///
    /// # Example
    ///
    /// ```ignore
    /// use rinch::dialogs::{message, MessageLevel};
    ///
    /// // Simple alert
    /// message("File saved successfully!")
    ///     .set_title("Success")
    ///     .show();
    ///
    /// // Confirmation dialog
    /// let confirmed = message("Are you sure you want to delete this file?")
    ///     .set_title("Confirm Delete")
    ///     .set_level(MessageLevel::Warning)
    ///     .confirm();
    /// ```
    pub struct MessageDialogBuilder {
        description: String,
        title: String,
        level: MessageLevel,
    }

    impl MessageDialogBuilder {
        /// Create a new message dialog with the given message.
        pub fn new(message: impl Into<String>) -> Self {
            Self {
                description: message.into(),
                title: String::new(),
                level: MessageLevel::Info,
            }
        }

        /// Set the dialog title.
        pub fn set_title(mut self, title: impl Into<String>) -> Self {
            self.title = title.into();
            self
        }

        /// Set the message level (Info, Warning, Error).
        pub fn set_level(mut self, level: MessageLevel) -> Self {
            self.level = level;
            self
        }

        /// Show an OK button only.
        pub fn show(self) {
            self.answer(MessageButtons::Ok);
        }

        /// Show OK/Cancel buttons and return whether OK was clicked.
        pub fn confirm(self) -> bool {
            self.answer(MessageButtons::OkCancel) == Some(MessageDialogResult::Ok)
        }

        /// Show Yes/No buttons and return whether Yes was clicked.
        pub fn ask(self) -> bool {
            self.answer(MessageButtons::YesNo) == Some(MessageDialogResult::Yes)
        }

        /// Show the dialog and wait for what was clicked.
        fn answer(self, buttons: MessageButtons) -> Option<MessageDialogResult> {
            blocking::show(move || {
                if blocking::spares_the_main_thread() {
                    let dialog = rfd::AsyncMessageDialog::new()
                        .set_description(self.description)
                        .set_title(self.title)
                        .set_level(self.level)
                        .set_buttons(buttons);
                    return pollster::block_on(dialog.show());
                }
                rfd::MessageDialog::new()
                    .set_description(self.description)
                    .set_title(self.title)
                    .set_level(self.level)
                    .set_buttons(buttons)
                    .show()
            })
        }
    }

    /// Create an open file dialog builder.
    ///
    /// # Example
    ///
    /// ```ignore
    /// use rinch::dialogs::open_file;
    ///
    /// if let Some(path) = open_file()
    ///     .add_filter("Rust Files", &["rs"])
    ///     .pick_file()
    /// {
    ///     println!("Opening: {}", path.display());
    /// }
    /// ```
    pub fn open_file() -> OpenFileDialog {
        OpenFileDialog::new()
    }

    /// Create a save file dialog builder.
    ///
    /// # Example
    ///
    /// ```ignore
    /// use rinch::dialogs::save_file;
    ///
    /// if let Some(path) = save_file()
    ///     .set_file_name("output.txt")
    ///     .save()
    /// {
    ///     println!("Saving to: {}", path.display());
    /// }
    /// ```
    pub fn save_file() -> SaveFileDialog {
        SaveFileDialog::new()
    }

    /// Create a folder picker dialog builder.
    ///
    /// # Example
    ///
    /// ```ignore
    /// use rinch::dialogs::pick_folder;
    ///
    /// if let Some(path) = pick_folder().pick() {
    ///     println!("Selected folder: {}", path.display());
    /// }
    /// ```
    pub fn pick_folder() -> FolderDialog {
        FolderDialog::new()
    }

    /// Create a message dialog builder.
    ///
    /// # Example
    ///
    /// ```ignore
    /// use rinch::dialogs::message;
    ///
    /// message("Operation completed!")
    ///     .set_title("Info")
    ///     .show();
    /// ```
    pub fn message(text: impl Into<String>) -> MessageDialogBuilder {
        MessageDialogBuilder::new(text)
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use web::*;

/// The browser's message dialogs: `window.alert` / `window.confirm`.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod web {
    /// The severity of a message. Natively it picks the dialog's icon; the
    /// browser draws none, so on the web it is accepted and ignored.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum MessageLevel {
        /// Information.
        #[default]
        Info,
        /// A warning.
        Warning,
        /// An error.
        Error,
    }

    /// Builder for message dialogs (alerts, confirmations), drawn by the
    /// browser with `window.alert` / `window.confirm`.
    pub struct MessageDialogBuilder {
        message: String,
        title: Option<String>,
    }

    impl MessageDialogBuilder {
        /// Create a new message dialog with the given message.
        pub fn new(message: impl Into<String>) -> Self {
            Self {
                message: message.into(),
                title: None,
            }
        }

        /// Set the dialog title. The browser has no title line of its own, so
        /// it is shown as the message's first line.
        pub fn set_title(mut self, title: impl Into<String>) -> Self {
            self.title = Some(title.into());
            self
        }

        /// Set the message level. Ignored in the browser.
        pub fn set_level(self, _level: MessageLevel) -> Self {
            self
        }

        fn text(&self) -> String {
            match &self.title {
                Some(title) if !title.is_empty() => format!("{title}\n\n{}", self.message),
                _ => self.message.clone(),
            }
        }

        /// Show the message with an OK button (`window.alert`).
        pub fn show(self) {
            if let Some(window) = web_sys::window() {
                let _ = window.alert_with_message(&self.text());
            }
        }

        /// Show OK / Cancel (`window.confirm`) and return whether OK was
        /// clicked. `false` when the page cannot show one (no window, or the
        /// browser suppressed the dialog).
        pub fn confirm(self) -> bool {
            web_sys::window()
                .and_then(|window| window.confirm_with_message(&self.text()).ok())
                .unwrap_or(false)
        }

        /// Ask a yes / no question and return whether it was answered yes.
        /// The browser's buttons read OK / Cancel; OK is yes.
        pub fn ask(self) -> bool {
            self.confirm()
        }
    }

    /// Create a message dialog builder.
    pub fn message(text: impl Into<String>) -> MessageDialogBuilder {
        MessageDialogBuilder::new(text)
    }
}
