//! A pasted bitmap and dropped image files, for an editor whose app takes
//! pictures itself (`EditorHandle::on_image_input`): the completion halves,
//! which is everything after the clipboard or the disk has answered.

use crate::app::editor_file_drop::{
    DroppedImage, offer_dropped_images, path_looks_like_an_image, read_dropped_image,
};
use crate::app::editor_paste::{apply_paste_at_anchor, bitmap_or_html, paste_read_arrived};
use crate::editor::{ImageInput, ImageInputSource, create_editor};
use rinch_clipboard::{ImageData, RichPaste};
use rinch_editor_core::serialize::node_to_html;
use rinch_editor_core::{Pos, Selection};
use std::cell::RefCell;
use std::rc::Rc;

const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

fn editor_with(html: &str, caret: usize) -> crate::editor::EditorHandle {
    let handle = create_editor();
    assert!(handle.load_html(html));
    handle.set_selection(Selection::cursor(Pos(caret)));
    handle
}

fn html(handle: &crate::editor::EditorHandle) -> String {
    node_to_html(&handle.doc())
}

/// What the app was offered, minus the anchor.
type Offered = Rc<RefCell<Vec<(ImageInputSource, Vec<u8>, String, Option<String>)>>>;

/// Register a callback that records every offer and answers `src-N`.
fn taking_pictures(handle: &crate::editor::EditorHandle) -> Offered {
    let offered: Offered = Rc::default();
    let log = offered.clone();
    handle.on_image_input(move |input: ImageInput| {
        let mut log = log.borrow_mut();
        log.push((input.source, input.bytes, input.mime, input.name));
        Some((format!("app-blob:{}", log.len()), String::new()))
    });
    offered
}

/// With the callback, a pasted bitmap reaches the app as a PNG file's bytes
/// and the document gets the `src` the app answered with: no `data:` URL.
#[test]
fn a_pasted_bitmap_is_offered_as_png_and_the_apps_src_is_what_is_inserted() {
    let handle = editor_with("<p>ab</p>", 2);
    let offered = taking_pictures(&handle);
    let anchor = handle.anchor_selection();
    // The person typed on while the clipboard was read.
    handle.set_selection(Selection::cursor(Pos(1)));
    assert!(handle.insert_text("X"));

    let bitmap = ImageData::new(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255]);
    assert!(apply_paste_at_anchor(
        &handle,
        &anchor,
        RichPaste::Image(bitmap),
        None
    ));

    let offered = offered.borrow();
    assert_eq!(offered.len(), 1);
    let (source, bytes, mime, name) = &offered[0];
    assert_eq!(*source, ImageInputSource::Paste);
    assert_eq!(&bytes[..8], PNG_MAGIC, "encoded, not raw pixels");
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .expect("a real PNG");
    let mut pixels = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut pixels).expect("its one frame");
    assert_eq!((info.width, info.height), (2, 1));
    assert_eq!(
        &pixels[..info.buffer_size()],
        &[255, 0, 0, 255, 0, 255, 0, 255]
    );
    assert_eq!(mime, "image/png");
    assert_eq!(*name, None);
    assert_eq!(html(&handle), r#"<p>Xa<img src="app-blob:1">b</p>"#);
    assert_eq!(
        handle.selection(),
        Selection::cursor(Pos(2)),
        "the caret stays where the person was typing, after the X"
    );
}

/// The app refusing (or answering later) inserts nothing now, and the
/// default `data:` URL is not what fills the gap.
#[test]
fn a_pasted_bitmap_the_app_does_not_answer_for_inserts_nothing() {
    let handle = editor_with("<p>ab</p>", 2);
    handle.on_image_input(|_| None);
    let anchor = handle.anchor_selection();
    let bitmap = ImageData::new(1, 1, vec![255, 0, 0, 255]);
    assert!(!apply_paste_at_anchor(
        &handle,
        &anchor,
        RichPaste::Image(bitmap),
        None
    ));
    assert_eq!(html(&handle), "<p>ab</p>");
}

#[test]
fn a_path_is_taken_for_an_image_by_its_extension() {
    for yes in ["a.png", "/x/y/Photo.JPG", "b.jpeg", "c.gif", "d.WebP"] {
        assert!(path_looks_like_an_image(std::path::Path::new(yes)), "{yes}");
    }
    for no in ["notes.txt", "png", "archive.png.zip", "drawing.svg", "x."] {
        assert!(!path_looks_like_an_image(std::path::Path::new(no)), "{no}");
    }
}

/// A dropped file is offered as its own bytes, typed by what they are, and
/// a file that only claims to be a picture is skipped.
#[test]
fn a_dropped_file_is_read_whole_and_typed_by_its_first_bytes() {
    let dir = std::env::temp_dir().join(format!("rinch-image-drop-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let real = dir.join("holiday.png");
    let mut bytes = PNG_MAGIC.to_vec();
    bytes.extend_from_slice(b"the rest of the file");
    std::fs::write(&real, &bytes).unwrap();
    // A JPEG that was named `.png`: its bytes decide.
    let misnamed = dir.join("scan.png");
    std::fs::write(&misnamed, b"\xff\xd8\xff\xe0 jfif").unwrap();
    let fake = dir.join("notes.png");
    std::fs::write(&fake, b"just some words").unwrap();

    let read = read_dropped_image(&real).expect("a PNG");
    assert_eq!(read.bytes, bytes, "the file's bytes, untouched");
    assert_eq!(read.mime, "image/png");
    assert_eq!(read.name.as_deref(), Some("holiday.png"));
    assert_eq!(
        read_dropped_image(&misnamed).map(|f| f.mime),
        Some("image/jpeg")
    );
    assert!(read_dropped_image(&fake).is_none());
    assert!(read_dropped_image(&dir.join("gone.png")).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

fn dropped(name: &str) -> DroppedImage {
    DroppedImage {
        bytes: name.as_bytes().to_vec(),
        mime: "image/png",
        name: Some(name.to_string()),
    }
}

/// Several files dropped at once land at the drop point, side by side, in
/// the order they were dropped.
#[test]
fn dropped_files_are_offered_in_order_and_land_side_by_side_at_the_drop_point() {
    let handle = editor_with("<p>ab</p>", 2);
    let offered = taking_pictures(&handle);
    let anchor = handle.anchor_selection();
    // The live caret is elsewhere by the time the files are read.
    handle.set_selection(Selection::cursor(Pos(3)));

    let n = offer_dropped_images(&handle, &anchor, vec![dropped("1.png"), dropped("2.png")]);
    assert_eq!(n, 2);
    let offered = offered.borrow();
    assert_eq!(
        offered
            .iter()
            .map(|(source, bytes, _, name)| (*source, bytes.clone(), name.clone()))
            .collect::<Vec<_>>(),
        vec![
            (
                ImageInputSource::Drop,
                b"1.png".to_vec(),
                Some("1.png".to_string())
            ),
            (
                ImageInputSource::Drop,
                b"2.png".to_vec(),
                Some("2.png".to_string())
            ),
        ]
    );
    assert_eq!(
        html(&handle),
        r#"<p>a<img src="app-blob:1"><img src="app-blob:2">b</p>"#
    );
}

/// The note the files were dropped on was replaced while they were read:
/// the app is not asked to store pictures for a place that is gone.
#[test]
fn a_drop_whose_document_was_replaced_offers_nothing() {
    let handle = editor_with("<p>ab</p>", 2);
    let offered = taking_pictures(&handle);
    let anchor = handle.anchor_selection();
    assert!(handle.load_html("<p>another note</p>"));
    assert_eq!(
        offer_dropped_images(&handle, &anchor, vec![dropped("1.png")]),
        0
    );
    assert!(offered.borrow().is_empty());
    assert_eq!(html(&handle), "<p>another note</p>");
}

/// The html and text a second read was asked to fall back to.
type SecondRead = Option<(String, Option<String>)>;

/// What the first clipboard read of a paste did: asked for the bitmap
/// (`Some`), or was applied at once (`None`; the document says what).
fn route(handle: &crate::editor::EditorHandle, content: RichPaste) -> SecondRead {
    let second: Rc<RefCell<SecondRead>> = Rc::default();
    let second_in = second.clone();
    paste_read_arrived(
        handle.clone(),
        handle.anchor_selection(),
        Ok((content, Some("plain".to_string()))),
        move |_, _, html, text| *second_in.borrow_mut() = Some((html, text)),
    );
    second.take()
}

/// A browser's "Copy image": the clipboard offers `<img src="https://…">`
/// as html beside the bitmap. With the callback, html that is pictures and
/// nothing else is NOT pasted; the bitmap is asked for instead. (Review
/// mutant M12, switching this branch off, survived the first suite.)
#[test]
fn a_copy_image_paste_asks_for_the_bitmap_and_does_not_paste_the_remote_img() {
    const COPY_IMAGE: &str = r#"<meta charset="utf-8"><img src="https://example.com/cat.png">"#;
    let handle = editor_with("<p>ab</p>", 2);
    let offered = taking_pictures(&handle);
    let second = route(&handle, RichPaste::Html(COPY_IMAGE.to_string()));
    assert_eq!(
        second,
        Some((COPY_IMAGE.to_string(), Some("plain".to_string()))),
        "the second read is asked for, with the html and text to fall back to"
    );
    assert_eq!(html(&handle), "<p>ab</p>", "and nothing is pasted yet");
    assert!(offered.borrow().is_empty());

    // Pictures and words: an ordinary html paste, no second read.
    let words = r#"<p>see <img src="https://example.com/cat.png"></p>"#;
    assert_eq!(route(&handle, RichPaste::Html(words.to_string())), None);
    assert_eq!(
        html(&handle),
        r#"<p>asee <img src="https://example.com/cat.png">b</p>"#
    );

    // No callback: the html is the paste, as before the callback existed.
    let plain = editor_with("<p>ab</p>", 2);
    assert_eq!(route(&plain, RichPaste::Html(COPY_IMAGE.to_string())), None);
    assert_eq!(
        html(&plain),
        r#"<p>a<img src="https://example.com/cat.png">b</p>"#
    );
}

/// The second read's answer: the bitmap when there is one, else the html
/// the first read brought.
#[test]
fn the_second_read_pastes_the_bitmap_or_falls_back_to_the_html() {
    use rinch_clipboard::ClipboardError;
    let bitmap = ImageData::new(1, 1, vec![255, 0, 0, 255]);
    assert!(matches!(
        bitmap_or_html(Ok(bitmap), "<img>".to_string()),
        RichPaste::Image(img) if img.width == 1 && img.bytes.len() == 4
    ));
    assert!(matches!(
        bitmap_or_html(Err(ClipboardError::TimedOut), "<img>".to_string()),
        RichPaste::Html(html) if html == "<img>"
    ));
}

/// A bitmap pasted where no image fits (a code block): the app is not
/// asked to store it.
#[test]
fn a_bitmap_pasted_into_a_code_block_is_not_offered() {
    let handle = editor_with("<pre><code>let x = 1;</code></pre>", 4);
    let offered = taking_pictures(&handle);
    let anchor = handle.anchor_selection();
    let bitmap = ImageData::new(1, 1, vec![255, 0, 0, 255]);
    assert!(!apply_paste_at_anchor(
        &handle,
        &anchor,
        RichPaste::Image(bitmap),
        None
    ));
    assert!(offered.borrow().is_empty());
}
