//! Copy, cut and paste in the rich-text editor, and the asynchronous
//! clipboard read that lands a paste where the user asked.

use super::*;

impl RinchApp {
    /// This app's document identity for scoping shared input state, or `None`
    /// before mount (issue #139).
    ///
    /// `doc_key()` answers `0` until `self.doc` is assigned while `next_doc_key`
    /// starts at `1`, so `Some(0)` would read as a real — and *shared* —
    /// document identity. Two pre-mount apps would then look like the same one.
    /// The sentinel rule is [`rinch_core::doc_identity`]'s, not a second copy of
    /// it: `push_dispatching_doc` applies the very same one to the very same key.
    pub(super) fn input_doc(&self) -> Option<u64> {
        rinch_core::doc_identity(self.doc_key())
    }

    /// Copy the focused editor's selection to the clipboard as both `text/html`
    /// (rich) and `text/plain` (the fall-back alternative). A no-op for an empty
    /// selection.
    ///
    /// The write is queued on the clipboard worker rather than awaited: the
    /// payload is already serialized, there is no result to act on, and waiting
    /// would put Ctrl+C behind whatever the worker is doing — including a paste
    /// stalled on a hung selection owner (issue #149).
    #[cfg(feature = "clipboard")]
    pub(super) fn editor_copy(&mut self, handle: &crate::editor::EditorHandle) {
        // Text selected in a node view's component is the selection there is
        // (`selection_owner`).
        if self.copy_text_selection() {
            return;
        }
        if let Some((html, text)) = handle.selection_clipboard() {
            crate::clipboard::copy_html_async(&html, Some(&text));
        }
    }

    /// Cut: copy the selection to the clipboard, then delete it. Returns whether the
    /// document changed.
    ///
    /// Nothing at all in a read-only editor, as in a `readonly` field: the delete
    /// would be refused (`EditorHandle::set_read_only`), and a Cut that only
    /// copies has changed the clipboard while appearing to do nothing.
    #[cfg(feature = "clipboard")]
    pub(super) fn editor_cut(&self, handle: &crate::editor::EditorHandle) -> bool {
        if handle.refuses_edits() {
            return false;
        }
        match handle.selection_clipboard() {
            Some((html, text)) => {
                crate::clipboard::copy_html_async(&html, Some(&text));
                handle.command("deleteSelection")
            }
            None => false,
        }
    }

    /// Paste the clipboard over the selection, preferring rich `text/html`, then a
    /// raw bitmap image, then `text/plain`. A bitmap is offered to the app when
    /// it asked for pictures (`EditorHandle::on_image_input`) and is otherwise
    /// inserted as a PNG `data:` URL.
    ///
    /// **Asynchronous** (issue #149). Reading the clipboard is a request to another
    /// process; against a hung X11 selection owner arboard waits up to four seconds,
    /// and this path used to make three such reads *in sequence* on the UI thread.
    /// Now the key is consumed immediately, one combined probe runs on the clipboard
    /// worker, and the insertion happens when it answers. Always returns `false`:
    /// nothing has changed yet, and the completion drives its own repaint by dirtying
    /// the document.
    #[cfg(feature = "clipboard")]
    pub(super) fn editor_paste(&self, handle: &crate::editor::EditorHandle) -> bool {
        // `dispatch_editor_paste` answers whether a clipboard read started; the
        // `bool` here is "did the document change", which is `false` either way —
        // the insertion, if there is one, happens when the read answers.
        Self::dispatch_editor_paste(handle, false);
        false
    }

    /// Paste the clipboard as **plain text**, dropping any rich formatting even when
    /// `text/html` is on the clipboard (the Ctrl+Shift+V "paste and match style"
    /// gesture). Asynchronous, like [`Self::editor_paste`].
    #[cfg(feature = "clipboard")]
    pub(super) fn editor_paste_plain(&self, handle: &crate::editor::EditorHandle) -> bool {
        // `dispatch_editor_paste` answers whether a clipboard read started; the
        // `bool` here is "did the document change", which is `false` either way —
        // the insertion, if there is one, happens when the read answers.
        Self::dispatch_editor_paste(handle, true);
        false
    }

    /// Read the clipboard off the UI thread and insert it into `handle` when it
    /// answers. `plain_only` is the Ctrl+Shift+V variant.
    ///
    /// # Where the content lands
    ///
    /// The selection is **anchored** at dispatch and the insertion happens at that
    /// anchor, mapped through everything the user did while the read was in flight
    /// (`EditorHandle::anchor_selection`). The alternatives are worse: a raw offset
    /// captured now is stale by the time a 4-second read returns, and the live caret
    /// is wherever the user has since wandered — the paste would land somewhere they
    /// never asked for. Mapping is what a transactional editor can offer, and it is
    /// exactly what the anchor does. If the document was *replaced* meanwhile
    /// (`load_doc`), or a collaborating peer removed or restructured the block
    /// the paste was aimed at, the anchor reports `None` and the paste is
    /// dropped rather than aimed at unrelated content.
    ///
    /// # Threads
    ///
    /// This is the `Send`/`!Send` boundary. The clipboard callback runs on the
    /// worker thread and may carry only `Send` data, so the insertion — which
    /// touches the `Rc`-based `EditorHandle` and the DOM — is *parked* on the main
    /// thread first and only its id crosses over. The result hops back through the
    /// runtime's cross-thread dispatcher, which also wakes the event loop, so the
    /// paste paints promptly.
    ///
    /// # Read-only
    ///
    /// A read-only editor (`EditorHandle::set_read_only`) starts **no read at all**:
    /// the insertion would be refused, and a read is not free to make and discard —
    /// against a hung X11 selection owner it waits up to four seconds, and some
    /// platforms raise a clipboard-access prompt for it. The web makes no such read
    /// either (a `readonly` capture field gets no `paste` event), so this is also
    /// what keeps the two backends saying the same thing. Answers whether a read was
    /// started, which is what pins that: the document alone cannot tell a refused
    /// insertion from a read that never happened.
    #[cfg(feature = "clipboard")]
    pub(super) fn dispatch_editor_paste(
        handle: &crate::editor::EditorHandle,
        plain_only: bool,
    ) -> bool {
        use rinch_clipboard::{ClipboardResult, RichPaste};

        if handle.refuses_edits() {
            return false;
        }
        let handle = handle.clone();
        let anchor = handle.anchor_selection();
        // Parked main-thread-side: this closure holds `!Send` UI state and never
        // leaves this thread. It is dropped unrun if the editor's component
        // unmounts first (rinch-core's parked-callback lifetime rule), which also
        // releases the anchor.
        let id = rinch_core::park_main_callback::<ClipboardResult<(RichPaste, Option<String>)>>(
            move |result| {
                paste_read_arrived(handle, anchor, result, Self::paste_bitmap_or_html);
            },
        );
        // The read is off this thread, and the answer comes back to it.
        let home = rinch_core::HostThread::current();
        let deliver = move |result| {
            home.run(move || rinch_core::resume_main_callback(id, result));
        };
        if plain_only {
            // Ctrl+Shift+V wants `text/plain` specifically — not "the text this
            // html reduces to" — so it reads that flavour and nothing else. One
            // read, so there is nothing for the combined probe to save here.
            crate::clipboard::paste_text_async(move |result| {
                deliver(result.map(|text| (RichPaste::Text(text), None)))
            });
        } else {
            // The text beside an html answer rides the same worker job: the
            // editor's paste hook (`Plugin::handle_paste`) sees both flavours,
            // as it does on the web, where the `paste` event carries both.
            crate::clipboard::paste_rich_with_text_async(deliver);
        }
        true
    }

    /// The second read of a paste whose html is pictures only, for an editor with
    /// an [`on_image_input`](crate::editor::EditorHandle::on_image_input)
    /// callback: the clipboard's bitmap, offered to the callback at `anchor`.
    /// When the clipboard holds no bitmap after all, `html` is pasted as it
    /// would have been. Asynchronous and anchored, like the first read.
    #[cfg(feature = "clipboard")]
    pub(super) fn paste_bitmap_or_html(
        handle: crate::editor::EditorHandle,
        anchor: crate::editor::SelectionAnchor,
        html: String,
        text: Option<String>,
    ) {
        use rinch_clipboard::{ClipboardResult, ImageData};

        let id =
            rinch_core::park_main_callback::<ClipboardResult<ImageData<'static>>>(move |result| {
                apply_paste_at_anchor(&handle, &anchor, bitmap_or_html(result, html), text);
            });
        let home = rinch_core::HostThread::current();
        crate::clipboard::paste_image_async(move |result| {
            home.run(move || rinch_core::resume_main_callback(id, result));
        });
    }
}

/// Insert clipboard `content` into `handle` at `anchor` — the completion half of
/// the asynchronous paste, always on the main thread. `text` is the `text/plain`
/// flavour offered beside an html `content` (`paste_rich_with_text`).
///
/// The anchor, not the live selection, is the insertion point: see
/// [`RinchApp::dispatch_editor_paste`]. An anchor that no longer resolves means the
/// document the user aimed at was replaced while the read was in flight, and the
/// paste is dropped rather than aimed at whatever now occupies those offsets.
///
/// Text and html go through `EditorHandle::paste`, the one paste entry point both
/// platforms share, so the editor's plugins see the paste (`Plugin::handle_paste`)
/// at the anchor before the default inserts it. A bitmap has no plugin hook: it is
/// offered to the app's `EditorHandle::on_image_input` callback as a PNG when
/// there is one, and otherwise goes in as an image node with a `data:` URL.
#[cfg(all(feature = "windowing", feature = "clipboard"))]
pub(super) fn apply_paste_at_anchor(
    handle: &crate::editor::EditorHandle,
    anchor: &crate::editor::SelectionAnchor,
    content: rinch_clipboard::RichPaste,
    text: Option<String>,
) -> bool {
    use rinch_clipboard::RichPaste;
    use rinch_editor_core::PasteContent;

    let Some(selection) = anchor.selection() else {
        return false;
    };
    match content {
        // An app that takes pictures itself is handed the PNG and answers with
        // the `src` (or inserts later, or refuses): no `data:` URL is made. It
        // is offered AT the anchor, so the caret of a person who moved on while
        // the clipboard was read stays where they are.
        RichPaste::Image(img) if handle.has_image_input_callback() => {
            image_rgba_to_png(img.width, img.height, &img.bytes).is_some_and(|png| {
                handle.offer_image_input_at(
                    anchor,
                    crate::editor::ImageInputSource::Paste,
                    png,
                    "image/png",
                    None,
                )
            })
        }
        RichPaste::Html(html) => {
            handle.set_selection(selection);
            handle.paste(&PasteContent::new(text, Some(html)))
        }
        RichPaste::Image(img) => {
            handle.set_selection(selection);
            image_rgba_to_png_data_url(img.width, img.height, &img.bytes)
                .is_some_and(|url| handle.insert_image(&url, ""))
        }
        RichPaste::Text(text) => {
            handle.set_selection(selection);
            handle.paste(&PasteContent::text(text))
        }
    }
}

/// The first clipboard read of an editor paste has answered: apply it at
/// `anchor`, or ask for a second read.
///
/// A browser's "Copy image" offers the picture twice: as html
/// (`<img src="https://…">`) and as the bitmap. The probe prefers html, so an
/// app that takes pictures itself (`EditorHandle::on_image_input`) would be
/// handed an `<img>` pointing wherever it was copied from and never the bytes.
/// For html that is pictures and nothing else, `second_read` is called to read
/// the bitmap ([`RinchApp::paste_bitmap_or_html`]; [`bitmap_or_html`] is what
/// it then pastes). Everything else is applied here.
#[cfg(all(feature = "windowing", feature = "clipboard"))]
pub(super) fn paste_read_arrived(
    handle: crate::editor::EditorHandle,
    anchor: crate::editor::SelectionAnchor,
    result: rinch_clipboard::ClipboardResult<(rinch_clipboard::RichPaste, Option<String>)>,
    second_read: impl FnOnce(
        crate::editor::EditorHandle,
        crate::editor::SelectionAnchor,
        String,
        Option<String>,
    ),
) {
    use rinch_clipboard::RichPaste;
    match result {
        Ok((RichPaste::Html(html), text))
            if handle.has_image_input_callback() && handle.html_is_only_images(&html) =>
        {
            second_read(handle, anchor, html, text);
        }
        Ok((content, text)) => {
            apply_paste_at_anchor(&handle, &anchor, content, text);
        }
        Err(_) => {}
    }
}

/// What the second read of a pictures-only html paste pastes: the bitmap when
/// the clipboard held one, and otherwise the html, as it would have been.
#[cfg(all(feature = "windowing", feature = "clipboard"))]
pub(super) fn bitmap_or_html(
    bitmap: rinch_clipboard::ClipboardResult<rinch_clipboard::ImageData<'static>>,
    html: String,
) -> rinch_clipboard::RichPaste {
    match bitmap {
        Ok(image) => rinch_clipboard::RichPaste::Image(image),
        Err(_) => rinch_clipboard::RichPaste::Html(html),
    }
}

/// Encode `width`×`height` RGBA8 pixels (the clipboard bitmap format) as a
/// `data:image/png;base64,…` URL for an image node `src`. Returns `None` if the
/// buffer isn't exactly `width * height * 4` bytes or PNG encoding fails.
///
/// `png` and `base64` are guaranteed present here: this is reached only via the
/// editor paste path, gated on `windowing`, which enables `dep:png`/`dep:base64`.
#[cfg(all(feature = "windowing", feature = "clipboard"))]
fn image_rgba_to_png_data_url(width: usize, height: usize, rgba: &[u8]) -> Option<String> {
    use base64::Engine;
    let png = image_rgba_to_png(width, height, rgba)?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&png);
    Some(format!("data:image/png;base64,{b64}"))
}

/// Encode `width`×`height` RGBA8 pixels (the clipboard bitmap format) as a PNG
/// file's bytes: what an [`on_image_input`](crate::editor::EditorHandle::on_image_input)
/// callback is handed for a pasted bitmap. `None` if the buffer isn't exactly
/// `width * height * 4` bytes or PNG encoding fails.
#[cfg(all(feature = "windowing", feature = "clipboard"))]
fn image_rgba_to_png(width: usize, height: usize, rgba: &[u8]) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || rgba.len() != width.checked_mul(height)?.checked_mul(4)? {
        return None;
    }
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(png)
}

#[cfg(all(test, feature = "windowing", feature = "clipboard"))]
mod async_paste_tests {
    use super::apply_paste_at_anchor;
    use crate::editor::create_editor;
    use rinch_clipboard::RichPaste;
    use rinch_editor_core::serialize::slice_to_text;
    use rinch_editor_core::{Pos, Selection};

    /// The whole document as plain text — enough to see *where* a paste landed.
    fn text_of(handle: &crate::editor::EditorHandle) -> String {
        let doc = handle.doc();
        let slice = doc.slice(0, doc.content_size()).expect("whole doc slices");
        slice_to_text(&slice)
    }

    fn editor_with(html: &str) -> crate::editor::EditorHandle {
        // An unmounted handle: the model works before the view exists, so the
        // paste completion is testable with no window, no layout and no clipboard.
        let handle = create_editor();
        assert!(handle.load_html(html));
        handle
    }

    /// The point of the anchor (#149): typing while a slow read is in flight must
    /// not drag the paste along with the caret. It lands where Ctrl+V was pressed.
    #[test]
    fn a_late_paste_lands_where_the_user_asked_not_at_the_live_caret() {
        let handle = editor_with("<p>hello world</p>");
        handle.set_selection(Selection::cursor(Pos(6))); // "hello| world"
        let anchor = handle.anchor_selection();

        // The user keeps typing at the end of the line while the clipboard stalls.
        handle.set_selection(Selection::cursor(Pos(12)));
        assert!(handle.insert_text("!"));

        assert!(apply_paste_at_anchor(
            &handle,
            &anchor,
            RichPaste::Text("THERE".into()),
            None
        ));
        assert_eq!(text_of(&handle), "helloTHERE world!");
    }

    /// Text typed *in front of* the anchor pushes it along, so the paste still
    /// splits the content at the point the user pointed at.
    #[test]
    fn an_edit_in_front_of_the_paste_carries_it() {
        let handle = editor_with("<p>hello world</p>");
        handle.set_selection(Selection::cursor(Pos(6)));
        let anchor = handle.anchor_selection();

        handle.set_selection(Selection::cursor(Pos(1)));
        assert!(handle.insert_text("AB"));

        assert!(apply_paste_at_anchor(
            &handle,
            &anchor,
            RichPaste::Text("X".into()),
            None
        ));
        assert_eq!(text_of(&handle), "ABhelloX world");
    }

    /// A plugin that claims the paste (`Plugin::handle_paste`) is handed the
    /// anchor's selection *mapped through* what was typed while the clipboard
    /// read was in flight, not the live caret: its transaction lands where the
    /// user pressed Ctrl+V. The typing is in front of the anchor, so the mapped
    /// position (8) differs from the raw one (6) and from the live caret (3).
    #[test]
    fn a_claiming_plugin_pastes_at_the_mapped_anchor() {
        use rinch_editor_core::{
            EditorState, Fragment, PasteContent, Plugin, PluginKey, Transaction,
        };
        use std::cell::Cell;
        use std::rc::Rc;

        /// Wraps the pasted text in brackets at the selection it was handed,
        /// and records where that was.
        struct Bracketer(Rc<Cell<Option<usize>>>);
        impl Plugin for Bracketer {
            fn key(&self) -> PluginKey {
                PluginKey("test.bracketer")
            }
            fn handle_paste(
                &self,
                state: &EditorState,
                paste: &PasteContent,
            ) -> Option<Transaction> {
                let at = state.selection.from().0;
                self.0.set(Some(at));
                let text = format!("[{}]", paste.text.as_deref()?);
                let node = state.schema().text_with_marks(&text, vec![]).ok()?;
                let mut tr = state.tr();
                tr.replace_with(at, at, Fragment::from_node(node)).ok()?;
                Some(tr)
            }
        }

        let handle = editor_with("<p>hello world</p>");
        let offered_at = Rc::new(Cell::new(None));
        assert!(handle.add_plugin(Rc::new(Bracketer(offered_at.clone()))));
        handle.set_selection(Selection::cursor(Pos(6))); // "hello| world"
        let anchor = handle.anchor_selection();

        // The user types in front of the anchor while the read is pending.
        handle.set_selection(Selection::cursor(Pos(1)));
        assert!(handle.insert_text("AB"));

        assert!(apply_paste_at_anchor(
            &handle,
            &anchor,
            RichPaste::Text("X".into()),
            None
        ));
        assert_eq!(
            offered_at.get(),
            Some(8),
            "the plugin saw the mapped anchor"
        );
        assert_eq!(text_of(&handle), "ABhello[X] world");
    }

    /// Ctrl+V on a writable editor, and the editor goes read-only (a role changed)
    /// while the clipboard read is in flight: the late insertion is refused where
    /// every other edit is, whatever the payload. A check at dispatch could not
    /// see this; the handle's gate does. The same paste lands when nothing locked
    /// the editor meanwhile.
    #[test]
    fn a_paste_that_lands_after_the_editor_went_read_only_is_refused() {
        let pastes = || {
            [
                RichPaste::Text("THERE".into()),
                RichPaste::Html("<p><b>THERE</b></p>".into()),
            ]
        };
        for locked_meanwhile in [false, true] {
            for paste in pastes() {
                let handle = editor_with("<p>hello world</p>");
                handle.set_selection(Selection::cursor(Pos(6)));
                let anchor = handle.anchor_selection();
                handle.set_read_only(locked_meanwhile);
                assert_eq!(
                    apply_paste_at_anchor(&handle, &anchor, paste, None),
                    !locked_meanwhile
                );
                let expected = if locked_meanwhile {
                    "hello world"
                } else {
                    "helloTHERE world"
                };
                assert_eq!(text_of(&handle), expected);
            }
        }
    }

    /// A read-only editor does not read the clipboard at all — neither Ctrl+V nor
    /// Ctrl+Shift+V. The document cannot show this: it is unchanged either way (the
    /// gate refuses the insertion), which is why `dispatch_editor_paste` answers
    /// whether it started a read. The writable control beside it says the answer is
    /// about the switch and not about the path being dead.
    #[test]
    fn a_read_only_editor_starts_no_clipboard_read() {
        // Keep the control's read off the developer's (and CI's absent) system
        // clipboard; idempotent and process-wide.
        rinch_clipboard::use_in_memory_clipboard();
        for plain_only in [false, true] {
            let handle = editor_with("<p>hello world</p>");
            assert!(
                super::RinchApp::dispatch_editor_paste(&handle, plain_only),
                "writable: the read starts"
            );
            handle.set_read_only(true);
            assert!(
                !super::RinchApp::dispatch_editor_paste(&handle, plain_only),
                "read-only: no read is started"
            );
            assert_eq!(text_of(&handle), "hello world");
        }
    }

    /// Rich HTML goes in as structure, at the anchor.
    #[test]
    fn rich_html_pastes_at_the_anchor() {
        let handle = editor_with("<p>ab</p>");
        handle.set_selection(Selection::cursor(Pos(2))); // "a|b"
        let anchor = handle.anchor_selection();

        assert!(apply_paste_at_anchor(
            &handle,
            &anchor,
            RichPaste::Html("<strong>BOLD</strong>".into()),
            None
        ));
        assert_eq!(text_of(&handle), "aBOLDb");
        handle.set_selection(Selection::text(Pos(3), Pos(7)));
        assert!(
            handle.is_mark_active("bold"),
            "the pasted run kept its mark, i.e. it went in as html not text"
        );
    }

    /// A document replaced mid-read drops the paste. Reusing the raw offset would
    /// drop the content into unrelated text.
    #[test]
    fn a_paste_into_a_replaced_document_is_dropped() {
        let handle = editor_with("<p>hello world</p>");
        handle.set_selection(Selection::cursor(Pos(6)));
        let anchor = handle.anchor_selection();

        handle.load_html("<p>completely different</p>");

        assert!(
            !apply_paste_at_anchor(&handle, &anchor, RichPaste::Text("X".into()), None),
            "an anchor into a replaced document must not resolve"
        );
        assert_eq!(text_of(&handle), "completely different");
    }

    /// An empty clipboard string is not an edit — the paste reports "nothing
    /// happened" rather than dispatching a no-op transaction.
    #[test]
    fn empty_text_is_not_pasted() {
        let handle = editor_with("<p>ab</p>");
        handle.set_selection(Selection::cursor(Pos(2)));
        let anchor = handle.anchor_selection();
        assert!(!apply_paste_at_anchor(
            &handle,
            &anchor,
            RichPaste::Text(String::new()),
            None
        ));
        assert_eq!(text_of(&handle), "ab");
    }

    /// A bitmap becomes a PNG `data:` URL image node at the anchor.
    #[test]
    fn a_bitmap_pastes_as_an_image_node() {
        use rinch_clipboard::ImageData;
        let handle = editor_with("<p>ab</p>");
        handle.set_selection(Selection::cursor(Pos(2)));
        let anchor = handle.anchor_selection();

        // 1×1 opaque red.
        let img = ImageData::new(1, 1, vec![255u8, 0, 0, 255]);
        assert!(apply_paste_at_anchor(
            &handle,
            &anchor,
            RichPaste::Image(img),
            None
        ));

        let doc = handle.doc();
        let html = rinch_editor_core::serialize::node_to_html(&doc);
        assert!(
            html.contains("<img") && html.contains("data:image/png;base64,"),
            "expected an image node with a data URL, got {html}"
        );
    }
}

#[cfg(all(test, feature = "windowing", feature = "clipboard"))]
mod paste_image_tests {
    use super::image_rgba_to_png_data_url;

    #[test]
    fn encodes_valid_rgba_as_a_png_data_url() {
        // 2×1 RGBA (red, green) = 8 bytes.
        let rgba = [255, 0, 0, 255, 0, 255, 0, 255];
        let url = image_rgba_to_png_data_url(2, 1, &rgba).expect("valid rgba encodes");
        assert!(url.starts_with("data:image/png;base64,"));
        // The payload decodes and carries the PNG magic signature.
        use base64::Engine;
        let b64 = url.strip_prefix("data:image/png;base64,").unwrap();
        let png = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .expect("base64 decodes");
        assert_eq!(
            &png[..8],
            &[0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n']
        );
    }

    #[test]
    fn rejects_a_mismatched_buffer() {
        // 2×2 RGBA needs 16 bytes; give it 8 → None (not a panic).
        assert!(image_rgba_to_png_data_url(2, 2, &[0; 8]).is_none());
        assert!(image_rgba_to_png_data_url(0, 0, &[]).is_none());
    }
}
