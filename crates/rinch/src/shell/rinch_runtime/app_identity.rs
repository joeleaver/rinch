//! The app's identity on Linux (its `app_id`), and decoding the window icon. Its desktop entry is `desktop_entry`'s.

/// Decode a PNG from raw bytes into RGBA pixel data.
///
/// Returns `(rgba_bytes, width, height)`.
pub(crate) fn decode_png_to_rgba(
    png_data: &[u8],
) -> Result<(Vec<u8>, u32, u32), Box<dyn std::error::Error>> {
    let decoder = png::Decoder::new(png_data);
    let mut reader = decoder.read_info()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf)?;
    let bytes = &buf[..info.buffer_size()];

    // Convert to RGBA8 if needed
    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut rgba = Vec::with_capacity(bytes.len() / 3 * 4);
            for chunk in bytes.chunks(3) {
                rgba.extend_from_slice(chunk);
                rgba.push(255);
            }
            rgba
        }
        other => {
            return Err(format!("Unsupported PNG color type: {:?}", other).into());
        }
    };

    Ok((rgba, info.width, info.height))
}

/// Decode a PNG icon from raw bytes into a winit Icon.
pub(super) fn load_window_icon(
    png_data: &[u8],
) -> Result<winit::icon::Icon, Box<dyn std::error::Error>> {
    let (rgba, width, height) = decode_png_to_rgba(png_data)?;
    let rgba_icon = winit::icon::RgbaIcon::new(rgba, width, height)?;
    Ok(rgba_icon.into())
}

/// The app id the last window was created with, for a service that has to
/// name the application to the desktop the same way the window does (the
/// global-shortcuts portal, `crate::hotkey`; notifications' `desktop-entry`
/// hint, `crate::notification`).
#[cfg(target_os = "linux")]
pub(super) static WINDOW_APP_ID: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// The app id this application presents to the desktop: the window's, once
/// one has been created, else the one a window would get with no
/// `WindowProps::app_id`.
#[cfg(target_os = "linux")]
#[cfg_attr(
    not(any(feature = "global-hotkeys", feature = "notifications")),
    allow(dead_code)
)]
pub(crate) fn current_app_id() -> String {
    WINDOW_APP_ID
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone()
        .unwrap_or_else(|| resolved_app_id(None))
}

/// The Wayland `app_id` / X11 `WM_CLASS` this window identifies itself by.
///
/// An app that sets `WindowProps::app_id` gets exactly that. Everything else
/// gets its **own** identity, derived from the executable's file stem, rather
/// than a constant shared with every other rinch application.
///
/// A shared default is not merely a cosmetic label. `install_wayland_icon`
/// writes `~/.local/share/applications/{app_id}.desktop` carrying
/// `Name={app_id}`, and compositors match a window to a desktop entry by
/// `app_id` — so under one constant, the first rinch app to ship an icon
/// supplies the dock icon *and* the displayed name for every other rinch app
/// on the machine, and they group together as a single application.
///
/// Falls back to `"rinch-app"` only when the executable path is unavailable,
/// which is where the old behaviour came from.
/// Linux names its windows by it; on the BSDs only the tray reads it (its
/// item id, #1529, #3716), as their windows get no app id yet.
#[cfg(any(target_os = "linux", all(freedesktop, feature = "system-tray")))]
pub(crate) fn resolved_app_id(explicit: Option<&str>) -> String {
    if let Some(id) = explicit {
        return id.to_string();
    }
    std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(app_id_from_exe_path)
        .unwrap_or_else(|| "rinch-app".to_string())
}

/// The `WindowProps::app_id` the running app declared, recorded when its
/// event loop starts. Read by the tray (`rinch::tray`, #1529) so a tray built
/// after that point reports the same identity as the window; a tray built
/// earlier (the usual order: in `main`, before `App::run`) cannot see it and
/// takes `TrayIconBuilder::with_id` or the executable name instead.
#[cfg(all(freedesktop, feature = "system-tray"))]
pub(super) static DECLARED_APP_ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// See [`DECLARED_APP_ID`].
#[cfg(all(freedesktop, feature = "system-tray"))]
pub(crate) fn declared_app_id() -> Option<&'static str> {
    DECLARED_APP_ID.get().map(String::as_str)
}

/// The identity an executable path implies: its **whole** file name.
///
/// Not `file_stem`. A stem truncates at the last dot, so the reverse-DNS
/// binary names this convention is built for — `com.example.notes` — would
/// register as `com.example` and collide with every sibling in that namespace,
/// which is the exact failure the derivation exists to prevent. Linux
/// executables carry no extension for a stem to usefully strip, nor do the
/// BSDs', the only other systems this is built for.
#[cfg(any(target_os = "linux", all(freedesktop, feature = "system-tray")))]
fn app_id_from_exe_path(path: &std::path::Path) -> Option<String> {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
}

/// Decode a PNG, resize to `target_size` x `target_size` with bilinear filtering, re-encode as PNG.
#[cfg(target_os = "linux")]
pub(super) fn resize_png_icon(
    png_data: &[u8],
    target_size: u32,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    // Decode source PNG
    let decoder = png::Decoder::new(png_data);
    let mut reader = decoder.read_info()?;
    let mut src_buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut src_buf)?;
    let src = &src_buf[..info.buffer_size()];
    let (sw, sh) = (info.width as usize, info.height as usize);

    // Convert to RGBA if needed
    let rgba_src: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => src.to_vec(),
        png::ColorType::Rgb => {
            let mut rgba = Vec::with_capacity(sw * sh * 4);
            for chunk in src.chunks(3) {
                rgba.extend_from_slice(chunk);
                rgba.push(255);
            }
            rgba
        }
        other => return Err(format!("Unsupported color type: {:?}", other).into()),
    };

    let ts = target_size as usize;
    let mut dst = vec![0u8; ts * ts * 4];

    // Bilinear downscale
    for dy in 0..ts {
        for dx in 0..ts {
            let sx_f = (dx as f64 + 0.5) * sw as f64 / ts as f64 - 0.5;
            let sy_f = (dy as f64 + 0.5) * sh as f64 / ts as f64 - 0.5;
            let x0 = (sx_f.floor() as isize).clamp(0, sw as isize - 1) as usize;
            let y0 = (sy_f.floor() as isize).clamp(0, sh as isize - 1) as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let y1 = (y0 + 1).min(sh - 1);
            let fx = (sx_f - x0 as f64).clamp(0.0, 1.0);
            let fy = (sy_f - y0 as f64).clamp(0.0, 1.0);

            for c in 0..4 {
                let p00 = rgba_src[(y0 * sw + x0) * 4 + c] as f64;
                let p10 = rgba_src[(y0 * sw + x1) * 4 + c] as f64;
                let p01 = rgba_src[(y1 * sw + x0) * 4 + c] as f64;
                let p11 = rgba_src[(y1 * sw + x1) * 4 + c] as f64;
                let val = p00 * (1.0 - fx) * (1.0 - fy)
                    + p10 * fx * (1.0 - fy)
                    + p01 * (1.0 - fx) * fy
                    + p11 * fx * fy;
                dst[(dy * ts + dx) * 4 + c] = val.round() as u8;
            }
        }
    }

    // Encode to PNG
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, target_size, target_size);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&dst)?;
    }
    Ok(out)
}

/// The Wayland/X11 application identity (issue #493 review).
///
/// These pin the property that makes the identity worth deriving at all: two
/// different rinch applications must not answer to the same `app_id`. A
/// constant default made every app that did not set one share a single desktop
/// identity — and because `install_wayland_icon` writes
/// `{app_id}.desktop` with `Name={app_id}`, that meant the first rinch app to
/// ship an icon supplied the dock icon and name for all the others.
#[cfg(all(test, target_os = "linux"))]
mod app_id_tests {
    use super::{app_id_from_exe_path, resolved_app_id};

    /// The identity `resolved_app_id` would derive from a given executable path.
    fn id_of(path: &str) -> Option<String> {
        app_id_from_exe_path(std::path::Path::new(path))
    }

    /// An explicit `app_id` is handed back untouched — never re-derived, and
    /// never blended with the executable name.
    #[test]
    fn an_explicit_app_id_is_used_verbatim() {
        assert_eq!(
            resolved_app_id(Some("com.example.notes")),
            "com.example.notes"
        );
    }

    /// The explicit value wins even when it happens to be the old constant, so
    /// an app that deliberately asks for `rinch-app` still gets it.
    #[test]
    fn an_explicit_app_id_equal_to_the_old_default_is_still_honoured() {
        assert_eq!(resolved_app_id(Some("rinch-app")), "rinch-app");
    }

    /// With nothing declared, the identity comes from *this* executable — the
    /// whole point. Asserting against the real `current_exe` file stem rather
    /// than a literal keeps the test true under `cargo test`, a renamed test
    /// binary, and CI alike.
    #[test]
    fn an_undeclared_app_id_is_derived_from_the_executable() {
        let expected = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()))
            .expect("the test binary has a path");
        assert!(!expected.is_empty());
        assert_eq!(resolved_app_id(None), expected);
    }

    /// The regression this replaces: an undeclared id must NOT be the shared
    /// constant. A test binary is never named `rinch-app`, so this fails the
    /// moment the derivation is dropped — which the equality test above would
    /// too, but this one names the defect.
    #[test]
    fn an_undeclared_app_id_is_not_the_shared_constant() {
        assert_ne!(
            resolved_app_id(None),
            "rinch-app",
            "every rinch app sharing one app_id makes compositors group them \
             as a single application and match one another's .desktop entry"
        );
    }

    /// Two different executables get two different identities. This is the
    /// property the collision fix rests on, and neither test above states it:
    /// both would pass a derivation that returned a constant of its own.
    #[test]
    fn different_executables_get_different_identities() {
        assert_ne!(id_of("/usr/bin/my-notes"), id_of("/usr/bin/my-paint"));
        assert_eq!(
            id_of("/home/u/target/release/my-notes"),
            Some("my-notes".into())
        );
    }

    /// A dotted, reverse-DNS binary name survives whole.
    ///
    /// This is the case that makes `file_name` the right call and `file_stem`
    /// the wrong one: a stem truncates at the last dot, so `com.example.notes`
    /// would register as `com.example` and collide with every sibling in that
    /// namespace — reintroducing, in a smaller blast radius, the exact
    /// collision this derivation exists to remove. A fixture using only
    /// undotted names cannot see the difference, because there `file_stem` and
    /// `file_name` agree.
    #[test]
    fn a_dotted_executable_name_is_not_truncated_at_the_dot() {
        assert_eq!(
            id_of("/usr/bin/com.example.notes"),
            Some("com.example.notes".into())
        );
        assert_ne!(
            id_of("/usr/bin/com.example.notes"),
            id_of("/usr/bin/com.example.paint")
        );
    }

    /// A path with no file name at all falls back rather than yielding an
    /// empty identity.
    #[test]
    fn a_path_with_no_file_name_yields_nothing_to_derive_from() {
        assert_eq!(id_of("/"), None);
    }
}
