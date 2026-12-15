//! Where this process's resident memory is, by mapping (`/proc/self/smaps`),
//! and what glibc's arenas hold free (`malloc_info`).
//!
//! Each mapping falls in one class:
//!
//! - `file:<name>`: a file mapping (a shared library, a font, the binary),
//!   by the file's name. File-backed pages are clean and reclaimable: the
//!   kernel can drop them under pressure and read them again, and they are
//!   shared with every process that maps the same file.
//! - `heap`: the main arena (`[heap]`, glibc's `brk` heap).
//! - `arena`: the heaps of glibc's secondary arenas. Each is a 64 MiB
//!   reservation on a 64 MiB boundary, read-write up to what it uses and
//!   `---p` above. The kernel can merge the read-write part with an
//!   anonymous mapping just below it, so one starts unaligned, and with
//!   the next heap when it is read-write to its end: a mapping that holds a
//!   boundary and runs, with the `---p` tail after it, to a reservation's
//!   end, with glibc's `heap_info` at its last boundary saying that heap is
//!   read-write to the mapping's end, is an arena from the lowest boundary
//!   whose headers, up to that one, each say their heap is read-write to
//!   its end. A mapping merged below an arena can itself hold a boundary
//!   (#3438), so the first boundary is not always the arena's. Its
//!   resident pages there are counted with `mincore`, and the rest of it
//!   is `anon`. A mapping that only starts on a boundary is not an arena
//!   without the header: the kernel places other anonymous mappings there
//!   too (#3431).
//! - `stack`: anonymous memory right above a one-page `---p` guard, which is
//!   how a thread's stack is mapped; the main stack is `[stack]`.
//! - `dri`: mappings of a `/dev/dri` device (GPU buffers the CPU maps).
//! - `shmem`: `memfd:`, SysV and deleted shared files (Wayland buffers,
//!   the driver's shared memory).
//! - `anon`: any other anonymous mapping (glibc's mmapped chunks, the
//!   driver's own anonymous mappings).
//! - `reserved`: anonymous `---p` address space (guard pages, arenas'
//!   unused tails).
//! - `special:<name>`: the kernel's own (`[vdso]`, `[vvar]`) and named
//!   anonymous mappings (`[anon:…]`).

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// A class's totals, KiB.
#[derive(Clone, Copy, Debug, Default)]
pub struct Totals {
    pub mappings: u64,
    pub size: u64,
    pub rss: u64,
    pub pss: u64,
    pub anonymous: u64,
    pub private_dirty: u64,
    pub swap: u64,
}

impl Totals {
    fn add(&mut self, o: &Totals) {
        self.mappings += o.mappings;
        self.size += o.size;
        self.rss += o.rss;
        self.pss += o.pss;
        self.anonymous += o.anonymous;
        self.private_dirty += o.private_dirty;
        self.swap += o.swap;
    }

    fn json(&self) -> String {
        format!(
            "{{\"n\":{},\"size\":{},\"rss\":{},\"pss\":{},\"anon\":{},\"private_dirty\":{},\"swap\":{}}}",
            self.mappings,
            self.size,
            self.rss,
            self.pss,
            self.anonymous,
            self.private_dirty,
            self.swap
        )
    }
}

struct Mapping {
    start: u64,
    end: u64,
    perms: String,
    path: String,
    t: Totals,
}

fn mappings() -> Vec<Mapping> {
    let smaps = std::fs::read_to_string("/proc/self/smaps").unwrap_or_default();
    let mut out: Vec<Mapping> = Vec::new();
    for line in smaps.lines() {
        let mut it = line.split_whitespace();
        let Some(first) = it.next() else { continue };
        if let Some((a, b)) = first.split_once('-')
            && let (Ok(start), Ok(end)) = (u64::from_str_radix(a, 16), u64::from_str_radix(b, 16))
        {
            let perms = it.next().unwrap_or("").to_string();
            // offset, dev, inode, then the path (which may hold spaces).
            let path: Vec<&str> = it.skip(3).collect();
            out.push(Mapping {
                start,
                end,
                perms,
                path: path.join(" "),
                t: Totals {
                    mappings: 1,
                    ..Totals::default()
                },
            });
            continue;
        }
        let Some(m) = out.last_mut() else { continue };
        let v: u64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        match first {
            "Size:" => m.t.size = v,
            "Rss:" => m.t.rss = v,
            "Pss:" => m.t.pss = v,
            "Anonymous:" => m.t.anonymous = v,
            "Private_Dirty:" => m.t.private_dirty = v,
            "Swap:" => m.t.swap = v,
            _ => {}
        }
    }
    out
}

/// Every class [`Breakdown::json`] prints, by prefix (`file` is printed
/// after them, with the files by name). Every mapping is in exactly one.
const CLASSES: [&str; 8] = [
    "heap", "arena", "stack", "anon", "dri", "shmem", "reserved", "special:",
];

const ARENA_ALIGN: u64 = 64 << 20;
const PAGE: u64 = 4096;

fn class(m: &Mapping, prev: Option<&Mapping>) -> String {
    let p = m.path.as_str();
    if p == "[heap]" {
        return "heap".into();
    }
    if p == "[stack]" {
        return "stack".into();
    }
    if p.starts_with('[') {
        return format!("special:{p}");
    }
    if p.starts_with("/dev/dri") {
        return "dri".into();
    }
    if p.starts_with("/memfd:") || p.starts_with("/SYSV") || p.ends_with("(deleted)") {
        return "shmem".into();
    }
    if !p.is_empty() {
        let name = p.rsplit('/').next().unwrap_or(p);
        return format!("file:{name}");
    }
    if m.perms.starts_with("---") {
        return "reserved".into();
    }
    if let Some(prev) = prev
        && prev.end == m.start
        && prev.end - prev.start == PAGE
        && prev.perms.starts_with("---")
        && prev.path.is_empty()
    {
        return "stack".into();
    }
    "anon".into()
}

/// Where the arena in `m` starts, if `m` holds one (see the module docs):
/// when `m` runs to a reservation's end, or to the `---p` tail that does,
/// and glibc's header at its last boundary says that heap is read-write to
/// `m.end`, the lowest boundary from which every header up to that one
/// says its heap is read-write to its end (`m.start` itself when it is on
/// one). The boundaries below that, if any, are an anonymous mapping the
/// kernel merged with the arena.
fn arena_start(m: &Mapping, next: Option<&Mapping>) -> Option<u64> {
    arena_start_by(m, next, heap_mprotect_size)
}

/// [`arena_start`] with the header read by `mprotect_size`, which gives the
/// `mprotect_size` of the heap whose header is at an address, if it can.
fn arena_start_by(
    m: &Mapping,
    next: Option<&Mapping>,
    mprotect_size: impl Fn(u64) -> Option<u64>,
) -> Option<u64> {
    if !m.path.is_empty() || m.perms.starts_with("---") {
        return None;
    }
    let boundary = m.start.next_multiple_of(ARENA_ALIGN);
    if boundary >= m.end {
        return None;
    }
    let reservation_end = m.end.next_multiple_of(ARENA_ALIGN);
    let tail_to_end = next.is_some_and(|n| {
        n.start == m.end
            && n.end >= reservation_end
            && n.perms.starts_with("---")
            && n.path.is_empty()
    });
    if m.end != reservation_end && !tail_to_end {
        return None;
    }
    // The layout alone is not an arena: a `---p` mapping above a boundary
    // looks the same for any large reservation, and an anonymous mapping
    // the kernel happens to place on a boundary (#3431) holds one too.
    // glibc's own headers say so: the last heap is read-write to `m.end`,
    // and every heap below it to its end. So the headers are read from the
    // top down: the first boundary need not be a heap's, since the
    // anonymous mapping merged below the arena can itself cross a
    // boundary (#3438), and the arena starts at the lowest boundary of the
    // unbroken run of full heaps under the last. Merged memory that holds
    // a full heap's `mprotect_size` by chance at a boundary's header offset
    // is counted as arena; the old first-boundary check had the same risk.
    let mut start = (m.end - 1) / ARENA_ALIGN * ARENA_ALIGN;
    if mprotect_size(start) != Some(m.end - start) {
        return None;
    }
    while start > boundary && mprotect_size(start - ARENA_ALIGN) == Some(ARENA_ALIGN) {
        start -= ARENA_ALIGN;
    }
    Some(start)
}

/// Where glibc's `heap_info` keeps `mprotect_size`, how far the heap is
/// read-write: after `ar_ptr`, `prev` and `size`.
const MPROTECT_SIZE_OFFSET: u64 = 24;

/// The `mprotect_size` of a heap whose `heap_info` is at `at`, read through
/// `/proc/self/mem`, so an address that is no longer mapped is an error,
/// not a fault.
fn heap_mprotect_size(at: u64) -> Option<u64> {
    use std::os::unix::fs::FileExt;
    let mem = std::fs::File::open("/proc/self/mem").ok()?;
    let mut word = [0u8; 8];
    mem.read_exact_at(&mut word, at + MPROTECT_SIZE_OFFSET)
        .ok()?;
    Some(u64::from_ne_bytes(word))
}

/// Resident KiB of this process's own pages in `start..end`, by `mincore`.
fn resident_kib(start: u64, end: u64) -> u64 {
    let pages = (end - start).div_ceil(PAGE) as usize;
    let mut vec = vec![0u8; pages];
    // SAFETY: mincore only reads the page tables, never the memory, so any
    // range is safe: one no longer mapped is an `ENOMEM` error. `vec` has a
    // byte for each page.
    let ok = unsafe {
        libc::mincore(
            start as *mut libc::c_void,
            (end - start) as libc::size_t,
            vec.as_mut_ptr(),
        )
    } == 0;
    if !ok {
        eprintln!(
            "mem-probe: mincore({start:#x}..{end:#x}): {}; counting none resident",
            std::io::Error::last_os_error()
        );
        return 0;
    }
    vec.iter().filter(|&&b| b & 1 != 0).count() as u64 * PAGE / 1024
}

/// The resident memory by class (see the module docs); files by name.
pub struct Breakdown {
    pub classes: BTreeMap<String, Totals>,
}

pub fn breakdown() -> Breakdown {
    breakdown_of(&mappings())
}

fn breakdown_of(maps: &[Mapping]) -> Breakdown {
    let mut classes: BTreeMap<String, Totals> = BTreeMap::new();
    for (i, m) in maps.iter().enumerate() {
        let prev = i.checked_sub(1).map(|j| &maps[j]);
        match arena_start(m, maps.get(i + 1)) {
            Some(start) if start == m.start => {
                classes.entry("arena".into()).or_default().add(&m.t);
            }
            Some(start) => {
                let (arena, rest) = split_at(m, start);
                classes.entry("arena".into()).or_default().add(&arena);
                classes.entry("anon".into()).or_default().add(&rest);
            }
            None => classes.entry(class(m, prev)).or_default().add(&m.t),
        }
    }
    Breakdown { classes }
}

/// `m`'s totals split at `start`: the arena from it up, and the rest. smaps
/// counts a mapping whole, so the arena's resident pages come from
/// `mincore`; they are private anonymous pages, so its PSS, anonymous and
/// private dirty are taken as its RSS. Swap stays with the rest.
fn split_at(m: &Mapping, start: u64) -> (Totals, Totals) {
    let size = (m.end - start) / 1024;
    let rss = resident_kib(start, m.end).min(m.t.rss);
    let arena = Totals {
        mappings: 1,
        size,
        rss,
        pss: rss.min(m.t.pss),
        anonymous: rss.min(m.t.anonymous),
        private_dirty: rss.min(m.t.private_dirty),
        swap: 0,
    };
    let rest = Totals {
        mappings: 0,
        size: m.t.size - size,
        rss: m.t.rss - arena.rss,
        pss: m.t.pss - arena.pss,
        anonymous: m.t.anonymous - arena.anonymous,
        private_dirty: m.t.private_dirty - arena.private_dirty,
        swap: m.t.swap,
    };
    (arena, rest)
}

impl Breakdown {
    /// The sum over classes whose name starts with `prefix`.
    pub fn sum(&self, prefix: &str) -> Totals {
        let mut t = Totals::default();
        for (_, v) in self.classes.iter().filter(|(k, _)| k.starts_with(prefix)) {
            t.add(v);
        }
        t
    }

    /// The classes' totals ([`CLASSES`], which sum to the process's RSS),
    /// then the `top` files with the most resident.
    pub fn json(&self, top: usize) -> String {
        let mut o = String::from("{");
        let mut first = true;
        for name in CLASSES {
            if !first {
                o.push(',');
            }
            first = false;
            let key = name.trim_end_matches(':');
            let _ = write!(o, "\"{key}\":{}", self.sum(name).json());
        }
        let _ = write!(o, ",\"file\":{}", self.sum("file:").json());
        let mut files: Vec<(&String, &Totals)> = self
            .classes
            .iter()
            .filter(|(k, _)| k.starts_with("file:"))
            .collect();
        files.sort_by_key(|f| std::cmp::Reverse(f.1.rss));
        o.push_str(",\"files\":{");
        for (i, (name, t)) in files.into_iter().take(top).enumerate() {
            if i > 0 {
                o.push(',');
            }
            let _ = write!(
                o,
                "{}:{}",
                crate::gpu_mem::json_str(&name["file:".len()..]),
                t.json()
            );
        }
        o.push_str("}}");
        o
    }
}

/// glibc's arenas from `malloc_info`: per arena, the bytes it has from the
/// system, the bytes it holds free (fastbins plus the rest), and the bytes
/// its heaps have made read-write (`aspace type="mprotect"`). For a
/// secondary arena that last is the size of its read-write mappings, which
/// the `arena` class is checked against: glibc gives a shrunk heap's top back
/// with `MADV_DONTNEED` and keeps it read-write, except under strict
/// overcommit (`vm.overcommit_memory=2`), where it would read larger.
#[derive(Clone, Copy, Debug, Default)]
pub struct Arena {
    pub system_kib: u64,
    pub free_kib: u64,
    pub mprotect_kib: u64,
}

pub fn malloc_arenas() -> Vec<Arena> {
    let xml = malloc_info_xml();
    // `MEM_PROBE_MALLOC_XML=PATH` keeps the whole report (the free chunks'
    // sizes per arena) for a closer look.
    if let Some(path) = std::env::var_os("MEM_PROBE_MALLOC_XML") {
        use std::io::Write as _;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = f.write_all(xml.as_bytes());
        }
    }
    let mut arenas = Vec::new();
    let mut cur: Option<Arena> = None;
    for line in xml.lines() {
        let line = line.trim();
        if line.starts_with("<heap nr=") {
            cur = Some(Arena::default());
        } else if line.starts_with("</heap>") {
            arenas.extend(cur.take());
        } else if let Some(a) = cur.as_mut() {
            if line.starts_with("<total type=\"fast\"") || line.starts_with("<total type=\"rest\"")
            {
                a.free_kib += attr(line, "size") / 1024;
            } else if line.starts_with("<system type=\"current\"") {
                a.system_kib = attr(line, "size") / 1024;
            } else if line.starts_with("<aspace type=\"mprotect\"") {
                a.mprotect_kib = attr(line, "size") / 1024;
            }
        }
    }
    arenas
}

fn attr(line: &str, name: &str) -> u64 {
    let key = format!("{name}=\"");
    line.find(&key)
        .and_then(|i| {
            let rest = &line[i + key.len()..];
            rest[..rest.find('"')?].parse().ok()
        })
        .unwrap_or(0)
}

fn malloc_info_xml() -> String {
    let mut buf: *mut libc::c_char = std::ptr::null_mut();
    let mut len: libc::size_t = 0;
    // SAFETY: open_memstream allocates `buf` and keeps it up to date with
    // what is written; it is read after fclose and freed once.
    unsafe {
        let f = libc::open_memstream(&mut buf, &mut len);
        if f.is_null() {
            return String::new();
        }
        libc::malloc_info(0, f);
        libc::fclose(f);
        if buf.is_null() {
            return String::new();
        }
        let s =
            String::from_utf8_lossy(std::slice::from_raw_parts(buf as *const u8, len)).into_owned();
        libc::free(buf.cast());
        s
    }
}

/// What glibc says the secondary arenas map read-write: the size the
/// `arena` class should have (the first arena is the main one, `heap`).
pub fn secondary_mapped_kib(arenas: &[Arena]) -> u64 {
    arenas.iter().skip(1).map(|a| a.mprotect_kib).sum()
}

pub fn arenas_json(arenas: &[Arena]) -> String {
    let system: u64 = arenas.iter().map(|a| a.system_kib).sum();
    let free: u64 = arenas.iter().map(|a| a.free_kib).sum();
    let mut o = format!(
        "{{\"count\":{},\"system_kb\":{system},\"free_kb\":{free},\
         \"secondary_mapped_kb\":{},\"each\":[",
        arenas.len(),
        secondary_mapped_kib(arenas)
    );
    for (i, a) in arenas.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        let _ = write!(o, "[{},{}]", a.system_kib, a.free_kib);
    }
    o.push_str("]}");
    o
}

#[cfg(test)]
mod tests;
