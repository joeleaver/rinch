//! H.264 through OpenH264: the bundled build, or Cisco's prebuilt
//! library loaded at run time (`media-cisco-openh264`).

use super::*;

/// Cisco's OpenH264 2.6.0 builds rinch-rtc accepts, by SHA-256: the one for
/// this platform only (from openh264-sys2 0.9.9's list of known builds).
#[cfg(feature = "media-cisco-openh264")]
const CISCO_SHA256: Option<&str> = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some("2f0cde7c6a6abcf5cae76942894ea42897fa677bce4ed6c91a24dd1b041d5f04")
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    Some("12e7b33623667cdab0e575170c147b1b36eadb77d0d2aa7ceb5afd3e58902140")
} else if cfg!(all(target_os = "linux", target_arch = "x86")) {
    Some("a46589ccc95df7565ff8b1722d3dead29c0809be28322dc763767e0aa35a6443")
} else if cfg!(all(target_os = "linux", target_arch = "arm")) {
    Some("df91866de0e93773019e30a8f2bdee8b15de4abe2bf89a228ae9f064ff1e85bb")
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some("052e98bfcf7a9167d22f3bbb3f5988ef79065591f36af8b52924b22b13624551")
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    Some("e3dc8bc01fe69363f61fd3c02fd27798537a585eadd38cd808f303d1ee505a19")
} else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
    Some("2076cb5675ec6c1a4c70e7a2a322552f547b6eeed649d6dfcd9e02a543b24691")
} else if cfg!(all(target_os = "windows", target_arch = "x86")) {
    Some("b0098db6acbd290a1fe13997d61d461e7327e39b42bf868db41faf498b7621a2")
} else if cfg!(all(target_os = "windows", target_arch = "aarch64")) {
    Some("fb75103938f4f47d119b983e06334df41a803bc72fb5c46e3623f6fea5782732")
} else if cfg!(all(target_os = "android", target_arch = "aarch64")) {
    Some("4d9bc54d2d38e53eb7bd551ec61acb8ad8320d8b957bda751cfdbdcbfabc3b07")
} else if cfg!(all(target_os = "android", target_arch = "arm")) {
    Some("45d8d77c119a488cad42549987a4a1ac50f634cfd6b08454c5565652e482022c")
} else if cfg!(all(target_os = "android", target_arch = "x86_64")) {
    Some("548fa57935ff0eaf0a1d44c7963c1681daa5bf4cef2b34029fcd20a1e71adf81")
} else if cfg!(all(target_os = "android", target_arch = "x86")) {
    Some("f8433906e94e719bed537b54e0cd5ae573798cdc3a16a567a25336e8597444bc")
} else {
    None
};

/// The loaded library: its canonical path, and the first handle, kept open
/// for the life of the process. Every encoder and decoder opens the same
/// canonical path again, which the dynamic loader answers with this
/// already-resident image (a reference count), never by reading the file.
#[cfg(feature = "media-cisco-openh264")]
struct Cisco {
    path: std::path::PathBuf,
    _resident: Mutex<openh264::OpenH264API>,
}

#[cfg(feature = "media-cisco-openh264")]
static CISCO: std::sync::OnceLock<Cisco> = std::sync::OnceLock::new();

/// Use Cisco's prebuilt OpenH264 library for H.264 (the
/// `media-cisco-openh264` feature; M3).
///
/// - `path` is the library the app downloaded from Cisco itself, separately
///   from the app, as Cisco's licence requires (Cisco ships it bzip2'd;
///   decompress it first). It must be **OpenH264 2.6.0** for this platform:
///   the file's SHA-256 is checked against that one build.
/// - The path is made absolute (canonicalised) before anything reads it; a
///   bare file name is not looked up on the system's library path.
/// - **A window remains** between the hash and the load: the file is read
///   and hashed, then the dynamic loader opens it again by that path (it
///   cannot load from memory). Whoever can replace the file in that moment
///   can have other code loaded. Keep the library where only the app's
///   own user can write, as for any library the app loads.
/// - Call it once. A second call with the same file is a no-op; with a
///   different one it is an error.
/// - Until it has succeeded, desktop peers offer and accept no H.264. With
///   `media-vp8` as well they have VP8 meanwhile; without it, no video
///   codec until then.
#[cfg(feature = "media-cisco-openh264")]
pub fn load_openh264(path: impl AsRef<std::path::Path>) -> Result<(), MediaError> {
    let canon = std::fs::canonicalize(path.as_ref()).map_err(|e| {
        MediaError::NotSupported(format!("OpenH264 library {}: {e}", path.as_ref().display()))
    })?;
    if let Some(c) = CISCO.get() {
        return if c.path == canon {
            Ok(())
        } else {
            Err(MediaError::Backend(format!(
                "OpenH264 is already loaded from {}",
                c.path.display()
            )))
        };
    }
    let Some(want) = CISCO_SHA256 else {
        return Err(MediaError::NotSupported(
            "Cisco ships no OpenH264 2.6.0 build for this platform".into(),
        ));
    };
    let bytes = std::fs::read(&canon)
        .map_err(|e| MediaError::NotSupported(format!("OpenH264 library: {e}")))?;
    use sha2::Digest;
    let got: String = sha2::Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if got != want {
        return Err(MediaError::NotSupported(format!(
            "{} is not Cisco's OpenH264 2.6.0 for this platform (SHA-256 {got})",
            canon.display()
        )));
    }
    // SAFETY: the file at this canonical path was just checked to be the
    // known build for this platform (the window until the loader opens it
    // again is documented above).
    let api = unsafe { openh264::OpenH264API::from_blob_path_unchecked(&canon) }
        .map_err(|e| MediaError::NotSupported(format!("OpenH264 library: {e}")))?;
    let set = CISCO.set(Cisco {
        path: canon.clone(),
        _resident: Mutex::new(api),
    });
    if set.is_err() && CISCO.get().is_some_and(|c| c.path != canon) {
        return Err(MediaError::Backend(
            "OpenH264 was loaded concurrently from another path".into(),
        ));
    }
    Ok(())
}

/// Whether this build can encode and decode H.264 now.
pub(crate) fn h264_available() -> bool {
    #[cfg(feature = "media-cisco-openh264")]
    {
        CISCO.get().is_some()
    }
    #[cfg(not(feature = "media-cisco-openh264"))]
    {
        true
    }
}

pub(crate) fn h264_api() -> Result<openh264::OpenH264API, MediaError> {
    #[cfg(feature = "media-cisco-openh264")]
    {
        let c = CISCO.get().ok_or_else(|| {
            MediaError::NotSupported(
                "H.264: call rinch_rtc::media::load_openh264 with Cisco's library first".into(),
            )
        })?;
        // SAFETY: the same canonical path load_openh264 checked; its image
        // is resident (`_resident`), so this only bumps its reference count.
        unsafe { openh264::OpenH264API::from_blob_path_unchecked(&c.path) }
            .map_err(|e| MediaError::NotSupported(format!("OpenH264 library: {e}")))
    }
    #[cfg(not(feature = "media-cisco-openh264"))]
    {
        Ok(openh264::OpenH264API::from_source())
    }
}
