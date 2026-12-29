//! Network-capable image loader (optional, requires `image-network` feature).
//!
//! HTTP(S) image loads go through [`rinch_http::fetch_blocking`] rather than a
//! private ureq call, so they share the app's one HTTP agent — its cookie jar,
//! connection pool and timeouts. Concretely, an image behind the same
//! cookie-session the app logged in with now loads authenticated, instead of
//! going out on a fresh, cookie-less agent. This runs on the image-decode worker
//! thread (`ImageLoader::load` is called off the main thread), which is exactly
//! what the blocking entry point is for.

// Network image loading is a native concern: image loads run on a background
// thread via `std::thread::spawn` (a no-op on wasm, where the browser fetches
// `<img>` itself), and the shared blocking client lives on the native target.
#[cfg(all(
    feature = "image-network",
    not(all(target_arch = "wasm32", target_os = "unknown"))
))]
use rinch_core::image::{ImageLoadResult, ImageLoader};

/// The largest image file [`NetworkImageLoader`] takes from a server, in MB
/// (1,000,000 bytes). The address often comes from content the app did not
/// write, and a small compressed answer can unpack to one that fills the memory.
#[cfg(all(
    feature = "image-network",
    not(all(target_arch = "wasm32", target_os = "unknown"))
))]
const MAX_IMAGE_MB: u64 = 100;

/// Image loader that supports both local files and HTTP(S) URLs.
///
/// Enabled with the `image-network` feature flag.
/// Falls back to filesystem loading for non-URL paths.
///
/// An image from a server may have 100 MB, after any HTTP compression; a larger
/// one fails to load. Local files have no such limit.
#[cfg(all(
    feature = "image-network",
    not(all(target_arch = "wasm32", target_os = "unknown"))
))]
pub struct NetworkImageLoader;

#[cfg(all(
    feature = "image-network",
    not(all(target_arch = "wasm32", target_os = "unknown"))
))]
impl ImageLoader for NetworkImageLoader {
    fn load(&self, src: &str) -> ImageLoadResult {
        if src.starts_with("http://") || src.starts_with("https://") {
            // Share the app's HTTP agent (cookie jar + connection pool) instead of
            // a fresh per-call agent, so authenticated image URLs carry the session.
            let request =
                rinch_http::Request::get(src).max_response_bytes(MAX_IMAGE_MB * 1_000_000);
            match rinch_http::fetch_blocking(request) {
                Ok(resp) if resp.ok() => ImageLoadResult::Loaded(resp.body),
                Ok(resp) => {
                    ImageLoadResult::Failed(format!("HTTP {} loading image {}", resp.status, src))
                }
                Err(rinch_http::HttpError::TooLarge) => ImageLoadResult::Failed(format!(
                    "Image {src} is larger than {MAX_IMAGE_MB} MB, the most loaded from a server"
                )),
                Err(e) => {
                    ImageLoadResult::Failed(format!("HTTP request failed for {}: {}", src, e))
                }
            }
        } else {
            // Fall through to file loading
            match std::fs::read(src) {
                Ok(bytes) => ImageLoadResult::Loaded(bytes),
                Err(e) => ImageLoadResult::Failed(format!("Failed to read {}: {}", src, e)),
            }
        }
    }
}

#[cfg(all(
    test,
    feature = "image-network",
    not(all(target_arch = "wasm32", target_os = "unknown"))
))]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// The answer to a load of a file of `megabytes`.
    fn load(megabytes: usize) -> ImageLoadResult {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/a.png", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                s.read_exact(&mut byte).unwrap();
                head.push(byte[0]);
            }
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
            let megabyte = vec![0; 1_000_000];
            for _ in 0..megabytes {
                // Refused once the loader has had enough.
                if s.write_all(&megabyte).is_err() {
                    return;
                }
            }
        });
        NetworkImageLoader.load(&url)
    }

    #[test]
    fn an_image_may_have_a_hundred_megabytes_and_no_more() {
        match load(100) {
            ImageLoadResult::Loaded(bytes) => assert_eq!(bytes.len(), 100_000_000),
            ImageLoadResult::Failed(e) => panic!("{e}"),
            _ => panic!("not a file"),
        }
        match load(101) {
            ImageLoadResult::Failed(e) => assert!(e.contains("larger than 100 MB"), "{e}"),
            _ => panic!("it was loaded"),
        }
    }
}
