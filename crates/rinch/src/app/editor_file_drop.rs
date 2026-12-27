//! Files dropped on the rich-text editor: who takes the drop, the drop
//! caret, and reading the pictures to offer the app.

use super::*;

impl RinchApp {
    /// A drop of files on an editor that takes pictures itself
    /// ([`on_image_input`](crate::editor::EditorHandle::on_image_input)): the
    /// caret goes to the drop point, the editor takes the keyboard, and every
    /// picture among `paths` is read off the UI thread and offered to the
    /// callback, in order, each as soon as it is read.
    ///
    /// Returns the paths the editor did **not** take, which are the app's own
    /// file-drop handler's: all of them when the editor takes nothing (the
    /// point is in no editor, the editor has no callback or refuses edits, no
    /// file is a picture), and otherwise the files that are not pictures.
    ///
    /// A file is a picture when its extension says so (`png`, `jpg`, `jpeg`,
    /// `gif`, `webp`), its first bytes agree
    /// ([`sniff_image_mime`](crate::editor::sniff_image_mime)) and it is at
    /// most [`MAX_DROPPED_IMAGE_BYTES`]: see [`dropped_file_is_a_picture`]. So
    /// a text file renamed `.png` is not claimed and reaches the app's handler
    /// like any other file.
    #[cfg(feature = "windowing")]
    pub(crate) fn editor_file_drop(
        &mut self,
        x: f32,
        y: f32,
        paths: Vec<std::path::PathBuf>,
        indicated: Option<super::DropCaret>,
    ) -> Vec<std::path::PathBuf> {
        let Some(claim) = self.claim_editor_file_drop_at(x, y, &paths, indicated.as_ref()) else {
            return paths;
        };
        let EditorDropClaim {
            handle,
            anchor,
            images,
            rest,
        } = claim;
        // The reads are off the UI thread (a photo is megabytes, and the file
        // may be on a slow mount). One offer is parked here per file, as a
        // paste's insertion is, and dropped unrun if the editor unmounts
        // first; each is resumed as soon as its file is read, so the files of
        // a drop are not all held in memory at once.
        let anchor = Rc::new(anchor);
        let ids: Vec<rinch_core::MainCallbackId> = images
            .iter()
            .map(|_| {
                let (handle, anchor) = (handle.clone(), anchor.clone());
                rinch_core::park_main_callback::<Option<DroppedImage>>(move |file| {
                    offer_dropped_images(&handle, &anchor, file.into_iter().collect());
                })
            })
            .collect();
        let home = rinch_core::HostThread::current();
        std::thread::spawn(move || {
            for (path, id) in images.iter().zip(ids) {
                let file = read_dropped_image(path);
                home.run(move || rinch_core::resume_main_callback(id, file));
            }
        });
        rest
    }

    /// [`Self::claim_editor_file_drop_at`] for a drop no drop caret showed.
    #[cfg(all(test, feature = "windowing"))]
    pub(crate) fn claim_editor_file_drop(
        &mut self,
        x: f32,
        y: f32,
        paths: &[std::path::PathBuf],
    ) -> Option<EditorDropClaim> {
        self.claim_editor_file_drop_at(x, y, paths, None)
    }

    /// The synchronous half of [`Self::editor_file_drop`]: decide whether the
    /// editor under `(x, y)` takes this drop and, if so, put its caret at the
    /// drop point and give it the keyboard (as a press there would, and as the
    /// browser runtime does). `None` when it takes nothing.
    ///
    /// When the drag showed a drop caret (`indicated`, #1649), the drop point
    /// is in that caret's editor and its document has not changed since, the
    /// caret goes where the drop caret was, not to whatever the drop point
    /// resolves to now.
    #[cfg(feature = "windowing")]
    pub(crate) fn claim_editor_file_drop_at(
        &mut self,
        x: f32,
        y: f32,
        paths: &[std::path::PathBuf],
        indicated: Option<&super::DropCaret>,
    ) -> Option<EditorDropClaim> {
        // Cheapest first: no disk is touched for a drop that cannot be the
        // editor's.
        if !paths.iter().any(|p| path_looks_like_an_image(p)) {
            return None;
        }
        let hit = self.editor_point(x, y)?;
        let handle = crate::editor::editor_for_doc(self.doc_key(), hit.container)?;
        if !handle.has_image_input_callback() || handle.refuses_edits() {
            return None;
        }
        let (images, rest): (Vec<_>, Vec<_>) = paths
            .iter()
            .cloned()
            .partition(|p| dropped_file_is_a_picture(p));
        if images.is_empty() {
            return None;
        }
        let pos = match indicated
            .filter(|caret| caret.container == hit.container && caret.doc.same_ref(&handle.doc()))
        {
            Some(caret) => caret.pos,
            None => hit.pos(&handle)?,
        };
        handle.set_selection(rinch_editor_core::Selection::cursor(pos));
        handle.focus();
        self.refresh_editor_overlays();
        let anchor = handle.anchor_selection();
        Some(EditorDropClaim {
            handle,
            anchor,
            images,
            rest,
        })
    }

    /// An OS file drag is over the window at `cursor`, hovering `path` when
    /// the platform names one (#1649): note it and place its drop caret.
    /// Answers whether an overlay changed.
    #[cfg(feature = "windowing")]
    pub(crate) fn note_file_drag(
        &mut self,
        cursor: (f32, f32),
        path: Option<&std::path::Path>,
    ) -> bool {
        let drag = self.file_drag.get_or_insert(super::FileDrag {
            cursor,
            picture: false,
            paths_known: false,
            suspended: false,
            caret: None,
        });
        if drag.suspended {
            // A hover after a pointer move: a new drag, not the one the move
            // interrupted (whose caret is hidden already).
            *drag = super::FileDrag {
                cursor,
                picture: false,
                paths_known: false,
                suspended: false,
                caret: None,
            };
        }
        drag.cursor = cursor;
        if let Some(path) = path {
            drag.paths_known = true;
            drag.picture |= path_looks_like_an_image(path);
        }
        self.place_file_drop_caret()
    }

    /// Put the drop caret of the OS file drag in flight where a drop at its
    /// pointer would land, in the editor under it that would take the drop:
    /// one with an [`on_image_input`](crate::editor::EditorHandle::on_image_input)
    /// callback that does not refuse edits, for a drag holding a path named
    /// like a picture — or naming no path yet (the paths arrive a moment
    /// after the drag enters; a drop that holds no picture inserts nothing).
    /// Anywhere else, no caret. Neither the selection nor the scroll moves:
    /// the drop does both. Answers whether an overlay changed.
    #[cfg(feature = "windowing")]
    pub(crate) fn place_file_drop_caret(&mut self) -> bool {
        let Some(drag) = self.file_drag.as_ref() else {
            return false;
        };
        let (x, y) = drag.cursor;
        let target = if drag.picture || !drag.paths_known {
            self.file_drop_target(x, y)
        } else {
            None
        };
        let old = self.file_drag.as_mut().and_then(|drag| drag.caret.take());
        let mut changed = false;
        if let Some(old) = &old
            && target.as_ref().is_none_or(|t| t.0 != old.container)
        {
            changed |= old.handle.show_drop_caret(None);
        }
        if let Some((container, handle, pos, affinity)) = target {
            changed |= handle.show_drop_caret(Some((pos, affinity)));
            let doc = handle.doc();
            if let Some(drag) = self.file_drag.as_mut() {
                drag.caret = Some(super::DropCaret {
                    container,
                    handle,
                    pos,
                    doc,
                });
            }
        }
        if changed {
            self.scene_dirty = true;
        }
        changed
    }

    /// The editor a picture dropped at `(x, y)` would land in, and where: its
    /// container, handle, position and the side of a soft wrap the point is
    /// on. The cheap half of [`Self::claim_editor_file_drop_at`]'s test — no file
    /// is read while a drag hovers.
    #[cfg(feature = "windowing")]
    pub(super) fn file_drop_target(
        &self,
        x: f32,
        y: f32,
    ) -> Option<(
        u64,
        crate::editor::EditorHandle,
        rinch_editor_core::Pos,
        rinch_core::dom::CaretAffinity,
    )> {
        let hit = self.editor_point(x, y)?;
        let handle = crate::editor::editor_for_doc(self.doc_key(), hit.container)?;
        if !handle.has_image_input_callback() || handle.refuses_edits() {
            return None;
        }
        let pos = hit.pos(&handle)?;
        let (affinity, _) = self.editor_hit_affinity(&handle, pos, y);
        Some((hit.container, handle, pos, affinity))
    }
}

/// A file drop an editor took: see [`RinchApp::claim_editor_file_drop_at`].
#[cfg(feature = "windowing")]
pub(crate) struct EditorDropClaim {
    pub(crate) handle: crate::editor::EditorHandle,
    /// The caret at the drop point, anchored.
    pub(crate) anchor: crate::editor::SelectionAnchor,
    /// The pictures, to be read and offered.
    pub(crate) images: Vec<std::path::PathBuf>,
    /// The other files of the drop: the app's file-drop handler's.
    pub(crate) rest: Vec<std::path::PathBuf>,
}

/// An image file dropped on an editor, read: its bytes, what they are, and the
/// file's name.
#[cfg(feature = "windowing")]
pub(crate) struct DroppedImage {
    pub(crate) bytes: Vec<u8>,
    pub(crate) mime: &'static str,
    pub(crate) name: Option<String>,
}

/// The largest dropped file an editor takes as a picture: 64 MiB. A bigger one
/// is not claimed (it goes to the app's own file-drop handler with the other
/// files, and a warning is logged): the file is read whole into memory and
/// handed to the app as one `Vec`, and a drop is an easy way to hand over a
/// video by mistake.
#[cfg(feature = "windowing")]
pub(crate) const MAX_DROPPED_IMAGE_BYTES: u64 = 64 << 20;

/// Whether a dropped path is taken for an image, by extension alone (no disk
/// access: the first, free test of who gets the drop).
#[cfg(feature = "windowing")]
pub(crate) fn path_looks_like_an_image(path: &std::path::Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["png", "jpg", "jpeg", "gif", "webp"]
            .iter()
            .any(|known| e.eq_ignore_ascii_case(known))
    })
}

/// Whether a dropped file is a picture the editor takes: named like one
/// ([`path_looks_like_an_image`]), a regular file of at most
/// [`MAX_DROPPED_IMAGE_BYTES`], and an image by its first bytes
/// ([`sniff_image_mime`](crate::editor::sniff_image_mime)). Reads twelve bytes,
/// on the UI thread: this is what decides who gets the drop, and a file that
/// is only *named* like a picture must reach the app's handler, not vanish.
#[cfg(feature = "windowing")]
pub(crate) fn dropped_file_is_a_picture(path: &std::path::Path) -> bool {
    use std::io::Read;
    if !path_looks_like_an_image(path) {
        return false;
    }
    // `metadata` follows a symlink; a device or a pipe is not a regular file,
    // so nothing here can read without end or block on an open.
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    if meta.len() > MAX_DROPPED_IMAGE_BYTES {
        tracing::warn!(
            "dropped image {} is {} bytes, over the {} the editor takes; left to the app's file-drop handler",
            path.display(),
            meta.len(),
            MAX_DROPPED_IMAGE_BYTES
        );
        return false;
    }
    let mut head = [0u8; 12];
    let mut filled = 0;
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    while filled < head.len() {
        match file.read(&mut head[filled..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => filled += n,
        }
    }
    crate::editor::sniff_image_mime(&head[..filled]).is_some()
}

/// Read a dropped file; `None` when it cannot be read, is over
/// [`MAX_DROPPED_IMAGE_BYTES`], or its first bytes are not an image rinch
/// decodes, whatever it is called. Runs off the UI thread. The claim has asked
/// [`dropped_file_is_a_picture`] already; the file may have changed since, so
/// the answer here is the one that counts, and no more than the limit is read.
#[cfg(feature = "windowing")]
pub(crate) fn read_dropped_image(path: &std::path::Path) -> Option<DroppedImage> {
    use std::io::Read;
    if !dropped_file_is_a_picture(path) {
        return None;
    }
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path).and_then(|file| {
        file.take(MAX_DROPPED_IMAGE_BYTES + 1)
            .read_to_end(&mut bytes)
    });
    if let Err(e) = read {
        tracing::warn!("dropped image {} could not be read: {e}", path.display());
        return None;
    }
    if bytes.len() as u64 > MAX_DROPPED_IMAGE_BYTES {
        return None;
    }
    let mime = crate::editor::sniff_image_mime(&bytes)?;
    Some(DroppedImage {
        bytes,
        mime,
        name: path.file_name().map(|n| n.to_string_lossy().into_owned()),
    })
}

/// Offer dropped image files to `handle`'s
/// [`on_image_input`](crate::editor::EditorHandle::on_image_input) callback,
/// the completion half of [`RinchApp::editor_file_drop`], on the main thread.
///
/// Every one is offered **at `anchor`**, where the drop was aimed (mapped
/// through whatever was typed while the files were read; a replaced document
/// drops the whole drop), and not at the live selection: the person's caret is
/// theirs. An inserted picture moves the anchor past itself, so pictures
/// answered at once land side by side in the order they were dropped, across
/// calls with the same anchor too. Returns how many were inserted by this call.
#[cfg(feature = "windowing")]
pub(crate) fn offer_dropped_images(
    handle: &crate::editor::EditorHandle,
    anchor: &crate::editor::SelectionAnchor,
    files: Vec<DroppedImage>,
) -> usize {
    let mut inserted = 0;
    for file in files {
        if handle.offer_image_input_at(
            anchor,
            crate::editor::ImageInputSource::Drop,
            file.bytes,
            file.mime,
            file.name,
        ) {
            inserted += 1;
        }
    }
    inserted
}
