//! Turning a loader's answer into a [`DecodedImage`]: the built-in file
//! loader, the raster and SVG decoders, `data:` URLs.

use super::*;

/// Built-in image loader that reads from the local filesystem.
pub struct FileImageLoader;

impl ImageLoader for FileImageLoader {
    fn load(&self, src: &str) -> ImageLoadResult {
        let path = src.strip_prefix("file://").unwrap_or(src);
        match std::fs::read(path) {
            Ok(bytes) => ImageLoadResult::Loaded(bytes),
            Err(e) => ImageLoadResult::Failed(format!("Failed to read {}: {}", src, e)),
        }
    }
}

/// Decode encoded image bytes (PNG, JPEG, GIF, WebP) into straight-alpha
/// RGBA8, or parse an SVG file (#2111), which is recognised by its content
/// ([`crate::svg_image::sniff_svg`]).
pub fn decode_image_bytes(bytes: &[u8]) -> Result<DecodedImage, String> {
    decode_image_bytes_for(bytes, false)
}

/// [`decode_image_bytes`], told whether the source names an SVG
/// ([`crate::svg_image::source_says_svg`]: a `.svg` path or an
/// `image/svg+xml` data URL). Such bytes that the raster decoders do not know
/// are parsed as SVG too, so their failure says why the SVG did not parse.
pub fn decode_image_bytes_for(bytes: &[u8], says_svg: bool) -> Result<DecodedImage, String> {
    if crate::svg_image::sniff_svg(bytes) {
        return crate::svg_image::decode_svg(bytes).map(DecodedImage::from_vector);
    }
    match decode_raster(bytes) {
        Ok(rgba) => {
            let (w, h) = (rgba.width(), rgba.height());
            Ok(DecodedImage::from_file(rgba.into_raw(), w, h))
        }
        Err(_) if says_svg => crate::svg_image::decode_svg(bytes).map(DecodedImage::from_vector),
        Err(e) => Err(format!("Failed to decode image: {}", e)),
    }
}

/// Decode a raster file under rinch's limit: the `image` crate's own defaults
/// (`load_from_memory`), with the allocation limit spelled from
/// [`MAX_DECODED_IMAGE_BYTES`](rinch_core::image::MAX_DECODED_IMAGE_BYTES),
/// the one decoded pixels handed over by an app are held to as well.
///
/// The pixels come back turned the way the file's EXIF orientation says
/// (#2785, `image-orientation: from-image`, which rinch always applies:
/// Stylo's servo build does not parse `image-orientation`, #2802), so the decoded
/// picture's size is its oriented size and paint draws it as it is. Which
/// EXIF counts is Chrome's rule ([`crate::image_metadata`]); a file with none,
/// or orientation 1, is decoded exactly as before.
///
/// A file tagged with an ICC profile that is not sRGB comes back converted to
/// sRGB (#2779, [`crate::image_color`], feature `color-management`): at 16
/// bits a channel when it was decoded at 16 (#2807), and through its grey
/// curve when it is a grey picture with a grey profile; an untagged or
/// sRGB-tagged file is not touched.
pub(super) fn decode_raster(bytes: &[u8]) -> image::ImageResult<image::RgbaImage> {
    use image::ImageDecoder;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(rinch_core::image::MAX_DECODED_IMAGE_BYTES);
    let format = image::guess_format(bytes)?;
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    reader.limits(limits.clone());
    // `ImageReader::decode`, with the decoder in hand to ask for its profile:
    // the output buffer is reserved against the limit, and the decoder is
    // then held to what is left of it for its own working memory.
    let mut decoder = reader.into_decoder()?;
    limits.reserve(decoder.total_bytes())?;
    decoder.set_limits(limits)?;
    #[cfg(feature = "color-management")]
    let to_srgb = if crate::image_color::color_management() {
        let icc = match format {
            // The image crate's JPEG decoder parses the headers again to
            // find it; the segments are read here instead, a walk over the
            // segment headers.
            image::ImageFormat::Jpeg => crate::image_color::jpeg_icc_profile(bytes),
            // Already parsed with the header (PNG `iCCP`, WebP `ICCP`).
            image::ImageFormat::Png | image::ImageFormat::WebP => {
                decoder.icc_profile().ok().flatten()
            }
            _ => None,
        };
        icc.and_then(|icc| crate::image_color::to_srgb(&icc))
    } else {
        None
    };
    let mut img = image::DynamicImage::from_decoder(decoder)?;
    if let Some(o) = crate::image_metadata::exif_orientation(format, bytes) {
        crate::image_metadata::orient(&mut img, o);
    }
    #[cfg(feature = "color-management")]
    if let Some(t) = to_srgb {
        return Ok(crate::image_color::convert(t.as_ref(), img));
    }
    Ok(img.into_rgba8())
}

/// Take decoded pixels an app handed over ([`ImageLoadResult::Decoded`]):
/// checked ([`rinch_core::image::check_rgba`]), never decoded, never copied.
pub fn decoded_rgba_image(
    width: u32,
    height: u32,
    rgba: Arc<[u8]>,
) -> Result<DecodedImage, String> {
    rinch_core::image::check_rgba(width, height, rgba.len()).map_err(|e| e.to_string())?;
    Ok(DecodedImage::new_shared(rgba, width, height))
}

/// Decode a `data:` URL's image in place: no loader is ever offered one
/// (#2100). The `<img>` and `background-image` paths both come here.
pub fn decode_data_url_image(src: &str) -> Result<DecodedImage, String> {
    let bytes = decode_data_uri(src).ok_or_else(|| "malformed data: URL".to_string())?;
    decode_image_bytes_for(&bytes, crate::svg_image::source_says_svg(src))
}

/// Ask `loader` (already resolved: [`effective_loader`]) and decode its
/// answer: one load, wherever it runs.
///
/// Every load produces exactly one answer. A loader is app code (a closure
/// over a blob store), and one that panics must not take the answer with it:
/// the source would stay "loading" for the life of the document, and a reload
/// of a loading source only waits for the answer on its way. So where panics
/// unwind, a panic in the loader or the decode is a failed load, which a
/// reload starts again like any other failure.
pub(super) fn load_and_decode(src: &str, loader: &dyn ImageLoader) -> Result<DecodedImage, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if src.starts_with("data:") {
            return decode_data_url_image(src);
        }
        // App code: untracked, so a signal it reads subscribes no effect
        // that happens to be running (CLAUDE.md, "Every app-callback invoke
        // runs untracked").
        match rinch_core::untracked_handler(|| loader.load(src)) {
            ImageLoadResult::Loaded(bytes) => {
                decode_image_bytes_for(&bytes, crate::svg_image::source_says_svg(src))
            }
            ImageLoadResult::Decoded {
                width,
                height,
                rgba,
            } => decoded_rgba_image(width, height, rgba),
            ImageLoadResult::Failed(e) => Err(e),
        }
    }))
    .unwrap_or_else(|panic| {
        let message = panic
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(no message)".to_string());
        Err(format!("image loader panicked: {message}"))
    })
}

/// The loader that answers for `src`: a scheme the app installed a loader for
/// is the app's to answer (process-wide, [`rinch_core::image::image_scheme_loader`]);
/// everything else is the document's loader's.
pub(super) fn effective_loader(
    src: &str,
    doc_loader: &Arc<dyn ImageLoader>,
) -> Arc<dyn ImageLoader> {
    rinch_core::image::image_scheme_loader(src).unwrap_or_else(|| doc_loader.clone())
}

/// The built-in file loader every document starts with, one instance for the
/// process: decoded pictures are shared by loader identity (#2757), so each
/// document having its own `FileImageLoader` would share nothing.
pub fn default_file_loader() -> Arc<dyn ImageLoader> {
    static FILE_LOADER: LazyLock<Arc<dyn ImageLoader>> =
        LazyLock::new(|| Arc::new(FileImageLoader));
    FILE_LOADER.clone()
}

/// Decode a `data:` URI into raw bytes.
///
/// `data:[<mediatype>][;base64],<data>`. The data is percent-decoded first,
/// as the fetch standard does; then, with `;base64`, decoded by its
/// forgiving base64: ASCII white space is ignored and padding is optional
/// (as Chrome decodes a `data:` URL). Without it, the percent-decoded bytes
/// are the data — the form an inline `data:image/svg+xml,%3Csvg…` takes
/// (#2111; before, only padded base64 decoded). Returns `None` if the URI has
/// no comma or its base64 is invalid.
pub fn decode_data_uri(src: &str) -> Option<Vec<u8>> {
    let comma = src.find(',')?;
    let header = &src[..comma];
    let data = percent_decode(&src.as_bytes()[comma + 1..]);
    let base64 = header
        .split(';')
        .skip(1)
        .any(|p| p.trim().eq_ignore_ascii_case("base64"));
    if !base64 {
        return Some(data);
    }
    use base64::Engine;
    let forgiving = base64::engine::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent),
    );
    let data: Vec<u8> = data
        .into_iter()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    forgiving.decode(data).ok()
}

/// `%XX` escapes to their bytes; a `%` not followed by two hex digits is kept
/// as it is (the URL standard's percent-decode).
pub(super) fn percent_decode(input: &[u8]) -> Vec<u8> {
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] == b'%'
            && let (Some(hi), Some(lo)) = (
                input.get(i + 1).copied().and_then(hex),
                input.get(i + 2).copied().and_then(hex),
            )
        {
            out.push(hi << 4 | lo);
            i += 3;
            continue;
        }
        out.push(input[i]);
        i += 1;
    }
    out
}
