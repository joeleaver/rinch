//! Availability on Windows: is the icon in the notification area?
//!
//! `tray-icon` adds it again when Explorer restarts (`TaskbarCreated`) and
//! does not look at whether that worked. A hidden window of rinch's own hears
//! the same broadcast, looks shortly after, and adds the icon until it holds.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW, KillTimer,
    RegisterClassW, RegisterWindowMessageW, SetTimer, SetWindowLongPtrW, WM_TIMER, WNDCLASSW,
};

/// How long after `TaskbarCreated` to look, which lets `tray-icon`, told by
/// the same broadcast, go first; and how long between one try and the next.
const LOOK_MS: u32 = 500;
const LOOK: usize = 1;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The message Explorer broadcasts when it has made a taskbar.
fn taskbar_created() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    // SAFETY: a NUL-terminated string.
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) })
}

struct Watched {
    tray: tray_icon::TrayIcon,
    tooltip: Rc<RefCell<Option<String>>>,
    tell: Box<dyn Fn(bool) + Send>,
}

impl Watched {
    /// Whether the icon is there: writing the tooltip it has already fails
    /// with no icon. (`TrayIcon::rect` cannot say: an icon kept in the
    /// overflow may have none.)
    fn is_shown(&self) -> bool {
        let tooltip = self.tooltip.borrow().clone();
        self.tray.set_tooltip(tooltip).is_ok()
    }

    /// Whether the icon is there, after adding it if it was not.
    fn settle(&self) -> bool {
        self.is_shown() || {
            let _ = self.tray.set_visible(true);
            self.is_shown()
        }
    }
}

/// The hidden window. Destroyed on drop.
pub(in crate::tray) struct Watch {
    hwnd: HWND,
    watched: *const Watched,
}

impl Watch {
    /// Watch `tray`, whose tooltip is kept in `tooltip`. `None` (said in the
    /// log) if the window cannot be made. On the thread that built the tray.
    pub(in crate::tray) fn start(
        tray: tray_icon::TrayIcon,
        tooltip: Rc<RefCell<Option<String>>>,
        tell: Box<dyn Fn(bool) + Send>,
    ) -> Option<Self> {
        let class = wide("rinch_tray_watch");
        // SAFETY: plain calls with NUL-terminated strings that outlive them.
        // Registering the class a second time fails harmlessly. The window is
        // a top-level one, never shown: a message-only window gets no
        // broadcasts.
        let hwnd = unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let mut wc: WNDCLASSW = std::mem::zeroed();
            wc.lpfnWndProc = Some(window_proc);
            wc.hInstance = instance;
            wc.lpszClassName = class.as_ptr();
            RegisterClassW(&wc);
            CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            let e = std::io::Error::last_os_error();
            tracing::warn!("tray: cannot watch for a new taskbar: {e}");
            return None;
        }
        let watched = Rc::into_raw(Rc::new(Watched {
            tray,
            tooltip,
            tell,
        }));
        // SAFETY: our own window, on its thread; the count the
        // pointer holds is given up only after the window is destroyed.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, watched as _) };
        Some(Self { hwnd, watched })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: `Watch` is not `Send`, so this is the window's thread. The
        // procedure sees no pointer from here on, and the count given up is
        // the one `start` took; a call of the procedure further down the
        // stack has its own.
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            DestroyWindow(self.hwnd);
            drop(Rc::from_raw(self.watched));
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let watched = || {
        // SAFETY: null, or the pointer `Watch::start` stored, whose count is
        // held until `Watch::drop` (on this thread) has cleared it.
        unsafe {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Watched;
            (!ptr.is_null()).then(|| {
                Rc::increment_strong_count(ptr);
                Rc::from_raw(ptr)
            })
        }
    };
    // Counted: talking to Explorer lets messages sent to this thread in, and
    // the app can drop the tray in one of them.
    if let Some(this) = watched() {
        if msg == taskbar_created() {
            // SAFETY: our own window.
            unsafe { SetTimer(hwnd, LOOK, LOOK_MS, None) };
            return 0;
        }
        if msg == WM_TIMER && wparam == LOOK {
            // A call into `tray-icon` under way further down the stack holds
            // the icon borrowed (`tray::reentry`): look on the next tick.
            let Some(shown) = super::super::reentry::try_call(|| this.settle()) else {
                return 0;
            };
            if watched().is_none() {
                return 0;
            }
            if shown {
                // SAFETY: our own window's timer.
                unsafe { KillTimer(hwnd, LOOK) };
            }
            (this.tell)(shown);
            return 0;
        }
    }
    // SAFETY: the system's default procedure.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
