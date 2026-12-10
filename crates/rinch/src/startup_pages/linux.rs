//! [`release_startup_pages`](super::release_startup_pages) on Linux: the
//! loaded objects from `dl_iterate_phdr`, the written ranges from
//! `/proc/self/smaps`, `madvise(MADV_DONTNEED)` on the rest.

use super::{ReleasedPages, releasable};
use std::ffi::{CStr, CString, c_int, c_void};

/// A loaded object: its name as the dynamic linker knows it (empty for the
/// program), its load address (`dlpi_addr`) and its never-written `PT_LOAD`
/// segments' address ranges.
pub(super) struct Object {
    name: CString,
    base: usize,
    pub(super) segments: Vec<(usize, usize)>,
}

/// The head of glibc's `struct link_map`, whose first field is the object's
/// load address; `dlinfo(RTLD_DI_LINKMAP)` gives a pointer to it.
#[repr(C)]
struct LinkMapHead {
    l_addr: usize,
}

/// A loaded object held open, so no other thread's `dlclose` can unmap it.
struct Held {
    handle: *mut c_void,
    segments: Vec<(usize, usize)>,
}

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: `handle` came from a successful dlopen in `hold`.
        unsafe { libc::dlclose(self.handle) };
    }
}

pub(super) fn release() -> ReleasedPages {
    let before = file_resident();
    let mut released = ReleasedPages {
        file_resident_before: before,
        file_resident_after: before,
        ..ReleasedPages::default()
    };
    // A debugger writes its breakpoints into code pages as private copies.
    // Without `/proc` there is no telling, so nothing is released then.
    if traced() != Some(false) {
        tracing::debug!("rinch: traced, or no /proc: startup pages not released");
        return released;
    }
    // SAFETY: sysconf has no preconditions.
    let page = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap_or(4096);
    // Hold every object first, and only then read which pages are written:
    // an object loaded (and relocated) meanwhile is either not in the list,
    // or held and its private copies already in smaps.
    let held: Vec<Held> = loaded_objects()
        .into_iter()
        .enumerate()
        .filter_map(|(i, object)| hold(i, object))
        .collect();
    let Some(written) = written_ranges() else {
        tracing::debug!("rinch: no /proc/self/smaps: startup pages not released");
        return released;
    };
    for object in &held {
        for (start, end) in releasable(&object.segments, &written, page) {
            // SAFETY: the range is inside a segment of a held object, at
            // the address the object is loaded at, that the object never
            // writes and in whose mappings smaps showed no anonymous or
            // swapped page: every page in it is the file's content, so
            // dropping the mapping loses nothing, and the next access maps
            // the same bytes again. An error (a locked mapping) leaves it as
            // it was.
            if unsafe { libc::madvise(start as *mut c_void, end - start, libc::MADV_DONTNEED) } == 0
            {
                released.advised += end - start;
            }
        }
    }
    drop(held);
    released.file_resident_after = file_resident();
    released
}

/// Take a reference to `object` (the `i`th from `dl_iterate_phdr`), if it
/// is still loaded at the address listed. `RTLD_NOLOAD` matches by name, so
/// a library unloaded and loaded again elsewhere since it was listed would
/// be held at its new address: its load address is checked against the
/// listed one, and a mismatch is let go.
fn hold(i: usize, object: Object) -> Option<Held> {
    // The program is listed first with an empty name. Another object with
    // no name, or the vDSO (no file backs it), is skipped.
    let name = object.name.to_bytes();
    if i > 0
        && (name.is_empty() || name.starts_with(b"linux-vdso") || name.starts_with(b"linux-gate"))
    {
        return None;
    }
    // SAFETY: `name` is a NUL-terminated string; RTLD_NOLOAD loads nothing
    // and runs no initializer, it only takes a reference.
    let handle = unsafe {
        if i == 0 {
            libc::dlopen(std::ptr::null(), libc::RTLD_LAZY)
        } else {
            libc::dlopen(object.name.as_ptr(), libc::RTLD_LAZY | libc::RTLD_NOLOAD)
        }
    };
    if handle.is_null() {
        return None;
    }
    let held = Held {
        handle,
        segments: object.segments,
    };
    let mut map: *mut LinkMapHead = std::ptr::null_mut();
    // SAFETY: `handle` is a live dlopen handle, and RTLD_DI_LINKMAP writes
    // a `struct link_map *` to the pointer it is given.
    let ok = unsafe { libc::dlinfo(handle, libc::RTLD_DI_LINKMAP, (&raw mut map).cast()) } == 0;
    // SAFETY: a non-null link map stays valid while the object is held, and
    // its first field is `l_addr`.
    (ok && !map.is_null() && unsafe { (*map).l_addr } == object.base).then_some(held)
}

/// Every loaded object, the program first.
pub(super) fn loaded_objects() -> Vec<Object> {
    unsafe extern "C" fn collect(
        info: *mut libc::dl_phdr_info,
        _size: usize,
        data: *mut c_void,
    ) -> c_int {
        // SAFETY: dl_iterate_phdr passes a valid `info` for the duration of
        // the call, and `data` is the `Vec<Object>` given below.
        let (info, objects) = unsafe { (&*info, &mut *data.cast::<Vec<Object>>()) };
        let name = if info.dlpi_name.is_null() {
            CString::default()
        } else {
            // SAFETY: a non-null `dlpi_name` is a NUL-terminated string.
            unsafe { CStr::from_ptr(info.dlpi_name) }.to_owned()
        };
        let mut segments = Vec::new();
        for i in 0..usize::from(info.dlpi_phnum) {
            // SAFETY: `dlpi_phdr` points at `dlpi_phnum` program headers.
            let ph = unsafe { &*info.dlpi_phdr.add(i) };
            if ph.p_type == libc::PT_LOAD && ph.p_flags & libc::PF_W == 0 {
                let start = (info.dlpi_addr as usize).wrapping_add(ph.p_vaddr as usize);
                segments.push((start, start + ph.p_memsz as usize));
            }
        }
        objects.push(Object {
            name,
            base: info.dlpi_addr as usize,
            segments,
        });
        0
    }
    let mut objects: Vec<Object> = Vec::new();
    // SAFETY: `collect` only reads what it is given and pushes to `objects`.
    unsafe { libc::dl_iterate_phdr(Some(collect), (&raw mut objects).cast()) };
    objects
}

/// The mappings with private copies of pages in them, resident
/// (`Anonymous:`) or swapped out (`Swap:`), from `/proc/self/smaps`: a
/// written page, a text relocation's, a breakpoint's must stay. `None` when
/// smaps cannot be read.
fn written_ranges() -> Option<Vec<(usize, usize)>> {
    parse_written(&std::fs::read_to_string("/proc/self/smaps").ok()?)
}

/// `None` unless every mapping has an `Anonymous:` line: a kernel that does
/// not report it cannot say which pages are written.
pub(super) fn parse_written(smaps: &str) -> Option<Vec<(usize, usize)>> {
    let mut out = Vec::new();
    // The current mapping, and whether it reported `Anonymous:`.
    let mut current: Option<((usize, usize), bool)> = None;
    for line in smaps.lines() {
        if let Some(range) = mapping_range(line) {
            if current.is_some_and(|(_, anonymous)| !anonymous) {
                return None;
            }
            current = Some((range, false));
            continue;
        }
        let Some((range, anonymous)) = current.as_mut() else {
            continue;
        };
        let kb = if let Some(kb) = line.strip_prefix("Anonymous:") {
            *anonymous = true;
            kb
        } else if let Some(kb) = line.strip_prefix("Swap:") {
            kb
        } else {
            continue;
        };
        // An unreadable size counts as written.
        let kb: u64 = kb
            .split_whitespace()
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(1);
        if kb > 0 && out.last() != Some(&*range) {
            out.push(*range);
        }
    }
    if current.is_some_and(|(_, anonymous)| !anonymous) {
        return None;
    }
    Some(out)
}

/// `start-end perms …`, a mapping's first line in smaps.
fn mapping_range(line: &str) -> Option<(usize, usize)> {
    let (range, _) = line.split_once(' ')?;
    let (start, end) = range.split_once('-')?;
    Some((
        usize::from_str_radix(start, 16).ok()?,
        usize::from_str_radix(end, 16).ok()?,
    ))
}

fn status_field(name: &str) -> Option<String> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find_map(|l| l.strip_prefix(name))
        .map(|v| v.trim().to_owned())
}

/// Whether a tracer is attached; `None` when `/proc/self/status` cannot be
/// read.
pub(super) fn traced() -> Option<bool> {
    status_field("TracerPid:").map(|pid| pid != "0")
}

/// `RssFile`, in bytes.
fn file_resident() -> usize {
    status_field("RssFile:")
        .and_then(|v| v.split_whitespace().next()?.parse::<usize>().ok())
        .map_or(0, |kb| kb * 1024)
}
