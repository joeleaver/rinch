//! The desktop and Android side of the window facts, vsync and `open_url`.

use super::{Initial, OpenUrlError, Presentation};

pub(super) fn initial_state() -> Initial {
    Initial {
        scale: 1.0,
        size: (0.0, 0.0),
        physical: (0, 0),
        focused: false,
    }
}

/// Nothing to watch: the runtime publishes.
pub(super) fn watch() {}

pub(super) fn set_vsync(on: bool) -> Presentation {
    #[cfg(feature = "windowing")]
    {
        super::VSYNC_OFF.store(!on, std::sync::atomic::Ordering::SeqCst);
        // Wake a running shell to apply it; before the loop starts the
        // window takes it when its renderer is made.
        if crate::shell::rinch_runtime::GLOBAL_PROXY.get().is_some() {
            crate::shell::rinch_runtime::send_native_event(
                crate::shell::rinch_runtime::RinchNativeEvent::ApplyVsync,
            );
        }
        super::PACING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .map_or(Presentation::Pending, |o| o.for_vsync(on))
    }
    #[cfg(not(feature = "windowing"))]
    {
        let _ = on;
        Presentation::Unsupported
    }
}

pub(super) fn vsync() -> bool {
    #[cfg(feature = "windowing")]
    {
        !super::VSYNC_OFF.load(std::sync::atomic::Ordering::SeqCst)
    }
    #[cfg(not(feature = "windowing"))]
    {
        true
    }
}

pub(super) fn initial_presentation() -> Presentation {
    if cfg!(feature = "windowing") {
        Presentation::Pending
    } else {
        Presentation::Unsupported
    }
}

pub(super) fn set_window_title(title: &str) {
    #[cfg(feature = "windowing")]
    {
        let doc = rinch_core::current_dispatching_doc();
        // An embedded `RinchContext`'s code: its host takes it (#2801).
        #[cfg(any(feature = "gpu-renderer", feature = "embed"))]
        if crate::embed::window_requests::capture_title(doc, title) {
            return;
        }
        {
            let mut stored = super::STORED_TITLE
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            stored.retain(|(d, _)| *d != doc);
            stored.push((doc, title.to_string()));
        }
        // Wake a running shell to apply it; before the loop starts (or
        // with no shell at all) nothing is queued: the window takes it
        // when it is created. A `TestApp` takes it as the shell would.
        #[cfg(feature = "testing")]
        let capturing = crate::testing::captures();
        #[cfg(not(feature = "testing"))]
        let capturing = false;
        if crate::shell::rinch_runtime::GLOBAL_PROXY.get().is_some() || capturing {
            crate::shell::rinch_runtime::send_native_event(
                crate::shell::rinch_runtime::RinchNativeEvent::ApplyWindowTitle,
            );
        }
    }
    #[cfg(not(feature = "windowing"))]
    let _ = title;
}

#[cfg(target_os = "android")]
pub(super) fn open_url(_url: &str) -> Result<(), OpenUrlError> {
    Err(OpenUrlError::Unsupported)
}

#[cfg(windows)]
pub(super) fn open_url(url: &str) -> Result<(), OpenUrlError> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let verb = wide("open");
    let file = wide(url);
    // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call;
    // every other argument may be null.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW answers a value above 32 on success.
    if result as isize > 32 {
        Ok(())
    } else {
        Err(OpenUrlError::Launch(format!(
            "ShellExecuteW failed ({})",
            result as isize
        )))
    }
}

/// Hand `url` to iOS, which opens it in the app registered for it. UIKit only
/// takes this on the main thread, so it is posted there; `Ok` means it was.
#[cfg(all(target_os = "ios", feature = "windowing"))]
pub(super) fn open_url(url: &str) -> Result<(), OpenUrlError> {
    let url = std::ffi::CString::new(url).map_err(|_| OpenUrlError::Invalid)?;
    crate::shell::event_host::on_event_thread(move |_| {
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        // SAFETY: on the main thread, as UIKit needs. The string outlives the
        // call that copies it, `URLWithString:` may answer nil, which is
        // checked, and `options` takes an empty dictionary.
        unsafe {
            let string: *mut AnyObject =
                msg_send![class!(NSString), stringWithUTF8String: url.as_ptr()];
            let ns_url: *mut AnyObject = msg_send![class!(NSURL), URLWithString: string];
            let app: *mut AnyObject = msg_send![class!(UIApplication), sharedApplication];
            if ns_url.is_null() || app.is_null() {
                tracing::warn!("open_url: iOS did not take the URL");
                return;
            }
            let options: *mut AnyObject = msg_send![class!(NSDictionary), dictionary];
            let done: *mut AnyObject = std::ptr::null_mut();
            let _: () = msg_send![app, openURL: ns_url, options: options, completionHandler: done];
        }
    });
    Ok(())
}

#[cfg(all(target_os = "ios", not(feature = "windowing")))]
pub(super) fn open_url(_url: &str) -> Result<(), OpenUrlError> {
    Err(OpenUrlError::Unsupported)
}

#[cfg(all(not(target_os = "android"), not(target_os = "ios"), not(windows)))]
pub(super) fn open_url(url: &str) -> Result<(), OpenUrlError> {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    launch(std::ffi::OsStr::new(program), url)
}

/// Start `program url` with no stdio and reap it on a thread of its own,
/// so the caller does not wait and no zombie is left behind.
#[cfg(all(not(target_os = "android"), not(target_os = "ios"), not(windows)))]
pub(super) fn launch(program: &std::ffi::OsStr, url: &str) -> Result<(), OpenUrlError> {
    use std::process::{Command, Stdio};
    let mut child = Command::new(program)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| OpenUrlError::Launch(format!("{}: {e}", program.to_string_lossy())))?;
    std::thread::Builder::new()
        .name("rinch-open-url".into())
        .spawn(move || {
            let _ = child.wait();
        })
        .map_err(|e| OpenUrlError::Launch(e.to_string()))?;
    Ok(())
}
