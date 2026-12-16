//! The Windows half of overlay windows: the extended styles and the activation hook.

use std::cell::RefCell;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, DefWindowProcW, GWL_EXSTYLE, GWLP_WNDPROC, MA_NOACTIVATE, STYLESTRUCT,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
    WM_MOUSEACTIVATE, WM_NCDESTROY, WM_STYLECHANGING, WNDPROC, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW,
};
#[cfg(target_pointer_width = "64")]
use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, SetWindowLongPtrW};
#[cfg(target_pointer_width = "32")]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowLongW as GetWindowLongPtrW, SetWindowLongW as SetWindowLongPtrW,
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// A subclassed window: the procedure it had, and what it asked for.
#[derive(Clone, Copy)]
struct Entry {
    hwnd: isize,
    old_proc: WNDPROC,
    no_activate: bool,
    tool_window: bool,
}

thread_local! {
    // Window procedures run on the window's thread, which is the one that
    // created it — rinch's main thread.
    static ENTRIES: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
}

fn entry(hwnd: HWND) -> Option<Entry> {
    ENTRIES.with(|e| e.borrow().iter().find(|e| e.hwnd == hwnd as isize).copied())
}

/// The extended style with what the overlay asked for laid over it.
/// winit rewrites `GWL_EXSTYLE` wholesale on every flag change
/// (`set_cursor_hittest`, `set_visible`, …), so this runs on every
/// `WM_STYLECHANGING`, not once.
fn adjust(ex_style: u32, entry: &Entry) -> u32 {
    let mut ex = ex_style;
    if entry.no_activate {
        ex |= WS_EX_NOACTIVATE;
    }
    if entry.tool_window {
        ex |= WS_EX_TOOLWINDOW;
        ex &= !WS_EX_APPWINDOW;
    }
    ex
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(e) = entry(hwnd) else {
        // Not ours (cannot happen while installed; be a valid procedure
        // anyway rather than answer 0 to everything).
        // SAFETY: the system's default procedure for a live window.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    match msg {
        // A click must not activate the window.
        WM_MOUSEACTIVATE if e.no_activate => return MA_NOACTIVATE as LRESULT,
        WM_STYLECHANGING if wparam as i32 == GWL_EXSTYLE => {
            let style = lparam as *mut STYLESTRUCT;
            if !style.is_null() {
                // SAFETY: for WM_STYLECHANGING, lParam is a STYLESTRUCT the
                // system lets the procedure change.
                unsafe { (*style).styleNew = adjust((*style).styleNew, &e) };
            }
        }
        WM_NCDESTROY => {
            ENTRIES.with(|v| v.borrow_mut().retain(|x| x.hwnd != hwnd as isize));
        }
        _ => {}
    }
    // SAFETY: the procedure the window had before ours.
    unsafe { CallWindowProcW(e.old_proc, hwnd, msg, wparam, lparam) }
}

/// Subclass the window and apply the extended styles once.
pub(super) fn install(window: &dyn Window, no_activate: bool, tool_window: bool) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let hwnd = handle.hwnd.get() as HWND;
    // An entry left by a window whose WM_NCDESTROY never reached us would
    // name a recycled HWND: replace it rather than skip this window.
    let previous = entry(hwnd);
    ENTRIES.with(|v| v.borrow_mut().retain(|x| x.hwnd != hwnd as isize));
    // SAFETY: `hwnd` is winit's live window, on its own thread.
    unsafe {
        let ours = proc as *const () as isize;
        let old = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, ours as _) as isize;
        let old_proc: WNDPROC = match previous {
            // Still subclassed by us (installed twice): chaining to
            // ourselves would recurse, so keep the procedure we wrapped.
            Some(prev) if old == ours => prev.old_proc,
            // SAFETY: a window procedure pointer, or 0 (`None`).
            _ => std::mem::transmute::<isize, WNDPROC>(old),
        };
        let entry = Entry {
            hwnd: hwnd as isize,
            old_proc,
            no_activate,
            tool_window,
        };
        ENTRIES.with(|v| v.borrow_mut().push(entry));
        // Write the adjusted style directly: Windows need not send
        // WM_STYLECHANGING for an unchanged value.
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, adjust(ex, &entry) as _);
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}
