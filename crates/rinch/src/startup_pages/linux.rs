//! [`release_startup_pages`](super::release_startup_pages) on Linux: the
//! loaded objects from `dl_iterate_phdr`, the written ranges from
//! `/proc/self/smaps`, `madvise(MADV_DONTNEED)` on the rest.

use super::{ReleasedPages, releasable};
use std::ffi::{CStr, CString, c_int, c_void};

/// A loaded object: its name as the dynamic linker knows it (empty for the
/// program) and its never-written `PT_LOAD` segments' address ranges.
struct Object {
    name: CString,
    segments: Vec<(usize, usize)>,
}

pub(super) fn release() -> ReleasedPages {
    let before = file_resident();
    let mut released = ReleasedPages {
        file_resident_before: before,
        file_resident_after: before,
        ..ReleasedPages::default()
    };
    // A debugger writes its breakpoints into code pages as private copies;
    // one set between reading smaps and the advice would be dropped.
    if traced() {
        tracing::debug!("rinch: traced, startup pages not released");
        return released;
    }
    // SAFETY: sysconf has no preconditions.
    let page = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap_or(4096);
    let written = written_ranges();
    for (i, object) in loaded_objects().iter().enumerate() {
        // Hold the object while its segments are advised: no other thread's
        // dlclose can unmap it, and its addresses be reused, meanwhile. The
        // program (the first object) is never unloaded. The vDSO, which no
        // file backs, is not dlopen-able and is skipped here.
        // SAFETY: `name` is a NUL-terminated string; RTLD_NOLOAD loads
        // nothing and runs no initializer, it only takes a reference.
        let handle = unsafe {
            if i == 0 {
                libc::dlopen(std::ptr::null(), libc::RTLD_LAZY)
            } else {
                libc::dlopen(object.name.as_ptr(), libc::RTLD_LAZY | libc::RTLD_NOLOAD)
            }
        };
        if handle.is_null() {
            continue;
        }
        for (start, end) in releasable(&object.segments, &written, page) {
            // SAFETY: the range is inside a segment the object never writes
            // and that holds no anonymous page, of an object held open, so
            // it is mapped from the object's file and every page in it is
            // that file's content: dropping the mapping loses nothing, and
            // the next access maps the same bytes again. An error (a locked
            // mapping) leaves it as it was.
            if unsafe { libc::madvise(start as *mut c_void, end - start, libc::MADV_DONTNEED) } == 0
            {
                released.advised += end - start;
            }
        }
        // SAFETY: `handle` came from the dlopen above.
        unsafe { libc::dlclose(handle) };
    }
    released.file_resident_after = file_resident();
    released
}

/// Every loaded object, the program first.
fn loaded_objects() -> Vec<Object> {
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
        objects.push(Object { name, segments });
        0
    }
    let mut objects: Vec<Object> = Vec::new();
    // SAFETY: `collect` only reads what it is given and pushes to `objects`.
    unsafe { libc::dl_iterate_phdr(Some(collect), (&raw mut objects).cast()) };
    objects
}

/// The mappings with anonymous pages in them, from `/proc/self/smaps`: a
/// private copy of a page (a written page, a text relocation's, a
/// breakpoint's) must stay.
fn written_ranges() -> Vec<(usize, usize)> {
    std::fs::read_to_string("/proc/self/smaps")
        .map(|smaps| parse_written(&smaps))
        .unwrap_or_default()
}

pub(super) fn parse_written(smaps: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut current = None;
    for line in smaps.lines() {
        if let Some(range) = mapping_range(line) {
            current = Some(range);
        } else if let (Some(range), Some(kb)) = (current, line.strip_prefix("Anonymous:")) {
            let kb: u64 = kb
                .split_whitespace()
                .next()
                .and_then(|n| n.parse().ok())
                .unwrap_or(1);
            if kb > 0 {
                out.push(range);
            }
        }
    }
    out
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

pub(super) fn traced() -> bool {
    status_field("TracerPid:").is_some_and(|pid| pid != "0")
}

/// `RssFile`, in bytes.
fn file_resident() -> usize {
    status_field("RssFile:")
        .and_then(|v| v.split_whitespace().next()?.parse::<usize>().ok())
        .map_or(0, |kb| kb * 1024)
}
