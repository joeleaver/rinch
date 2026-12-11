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
//!   anonymous mapping just below it, so one starts unaligned: a mapping
//!   that holds a boundary and runs, with the `---p` tail after it, to the
//!   reservation's end, with glibc's `heap_info` at the boundary saying
//!   the heap is read-write that far, is an arena from the boundary up.
//!   Its resident pages there are counted with `mincore`, and the rest of
//!   it is `anon`.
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
/// `m.start` itself when it is on a boundary (one heap, or several merged),
/// a boundary inside `m` when `m` runs from it to the reservation's end, or
/// to the `---p` tail that does, and glibc's header at the boundary says
/// its heap is read-write to `m.end`.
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
    if m.start.is_multiple_of(ARENA_ALIGN) {
        return Some(m.start);
    }
    let boundary = m.start.next_multiple_of(ARENA_ALIGN);
    let reservation_end = boundary + ARENA_ALIGN;
    if boundary >= m.end {
        return None;
    }
    let tail_to_end = next.is_some_and(|n| {
        n.start == m.end
            && n.end >= reservation_end
            && n.perms.starts_with("---")
            && n.path.is_empty()
    });
    if m.end != reservation_end && !tail_to_end {
        return None;
    }
    // A `---p` mapping above a boundary is not yet an arena: any large
    // reservation looks the same. glibc's own header says so.
    (mprotect_size(boundary) == Some(m.end - boundary)).then_some(boundary)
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
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;

    fn anon(start: u64, end: u64, perms: &str) -> Mapping {
        Mapping {
            start,
            end,
            perms: perms.into(),
            path: String::new(),
            t: Totals::default(),
        }
    }

    #[test]
    fn where_an_arena_starts() {
        let b = 5 * ARENA_ALIGN;
        let end = b + ARENA_ALIGN;
        // glibc's header at `b`, saying the heap is read-write to `m.end`.
        let start = |m: &Mapping, next: Option<&Mapping>| {
            arena_start_by(m, next, |at| (at == b).then_some(m.end - b))
        };
        // On the boundary: the arena is the whole mapping.
        assert_eq!(start(&anon(b, b + MIB, "rw-p"), None), Some(b));
        // Merged with a mapping below, and the `---p` tail after it.
        let tail = anon(b + MIB, end, "---p");
        assert_eq!(
            start(&anon(b - 2 * MIB, b + MIB, "rw-p"), Some(&tail)),
            Some(b)
        );
        // A tail merged with what follows the reservation runs past its end.
        let long_tail = anon(b + MIB, end + MIB, "---p");
        assert_eq!(
            start(&anon(b - 2 * MIB, b + MIB, "rw-p"), Some(&long_tail)),
            Some(b)
        );
        // The right layout, but a header that disagrees (or none): not an arena.
        for header in [Some(2 * MIB), None] {
            assert_eq!(
                arena_start_by(&anon(b - 2 * MIB, b + MIB, "rw-p"), Some(&tail), |_| header),
                None
            );
        }
        // A full arena, read-write to the reservation's end.
        assert_eq!(start(&anon(b - MIB, end, "rw-p"), None), Some(b));
        // Holding a boundary is not enough: the tail must reach the end.
        let short_tail = anon(b + MIB, end - MIB, "---p");
        assert_eq!(
            start(&anon(b - MIB, b + MIB, "rw-p"), Some(&short_tail)),
            None
        );
        assert_eq!(start(&anon(b - MIB, b + MIB, "rw-p"), None), None);
        // No boundary inside, a reservation, a file.
        assert_eq!(start(&anon(b + MIB, b + 2 * MIB, "rw-p"), None), None);
        assert_eq!(start(&anon(b, end, "---p"), None), None);
        let file = Mapping {
            path: "/usr/lib/libc.so.6".into(),
            ..anon(b, b + MIB, "r--p")
        };
        assert_eq!(start(&file, None), None);
    }

    /// The `heap_info` offset against real glibc: a thread's allocation
    /// lies in its arena's heap, whose header says how far the heap is
    /// read-write, which is where smaps says its read-write part ends. The
    /// heap is grown and freed first, so glibc shrinks its `size` below its
    /// `mprotect_size` and reading the wrong field fails.
    #[test]
    fn heap_info_of_a_real_arena() {
        std::thread::spawn(|| {
            let grown: Vec<Vec<u8>> = (0..64).map(|_| vec![1u8; 32 << 10]).collect();
            drop(grown);
            let v = vec![1u8; 4096];
            let at = v.as_ptr() as u64;
            let boundary = at - at % ARENA_ALIGN;
            let maps = mappings();
            let m = maps
                .iter()
                .find(|m| m.start <= at && at < m.end)
                .expect("the allocation is mapped");
            assert!(m.perms.starts_with("rw"), "{}", m.perms);
            assert_eq!(heap_mprotect_size(boundary), Some(m.end - boundary));
            drop(v);
        })
        .join()
        .unwrap();
    }

    /// The arena class against glibc's own count, and an arena-shaped
    /// reservation whose read-write part the kernel merged with a page below
    /// the boundary. One test, so no other test's mappings come and go
    /// between the two counts.
    #[test]
    fn arenas_against_malloc_info_and_a_merged_mapping() {
        // Threads that allocate get arenas of their own; arenas outlive them.
        let threads: Vec<_> = (0..4)
            .map(|_| {
                std::thread::spawn(|| {
                    let v: Vec<Box<[u8; 4096]>> = (0..64).map(|_| Box::new([1; 4096])).collect();
                    v.len()
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        // The test harness's other threads can open an arena between the two
        // reads: take a pair that the same count of arenas brackets.
        let (classed, mapped) = (0..20)
            .find_map(|_| {
                let before = malloc_arenas();
                let classed = breakdown().sum("arena").size;
                let after = malloc_arenas();
                let mapped = secondary_mapped_kib(&after);
                (before.len() == after.len() && secondary_mapped_kib(&before) == mapped)
                    .then_some((classed, mapped))
            })
            .expect("glibc's arenas kept changing");
        assert!(mapped > 0, "no secondary arena to compare");
        assert_eq!(classed, mapped, "arena KiB: smaps against malloc_info");

        // A reservation laid out as glibc lays out an arena, with one page
        // below the boundary made read-write as well: mprotect leaves the
        // two parts of one mapping with the same flags, so they merge.
        let reserve = 3 * ARENA_ALIGN;
        // SAFETY: a fresh anonymous reservation of this process, unmapped
        // below; only the parts made read-write are touched.
        let base = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                reserve as libc::size_t,
                libc::PROT_NONE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
                -1,
                0,
            )
        };
        assert_ne!(base, libc::MAP_FAILED);
        // Two pages in, so the mapping below the boundary does not start
        // at the reservation's own start.
        let boundary = (base as u64 + 2 * PAGE).next_multiple_of(ARENA_ALIGN);
        let low = boundary - PAGE;
        let used = MIB;
        let header = (boundary + MPROTECT_SIZE_OFFSET) as *mut u64;
        // SAFETY: `low..boundary + used` lies inside the reservation.
        unsafe {
            assert_eq!(
                libc::mprotect(
                    low as *mut libc::c_void,
                    (PAGE + used) as libc::size_t,
                    libc::PROT_READ | libc::PROT_WRITE,
                ),
                0
            );
            std::ptr::write_bytes(low as *mut u8, 1, (PAGE + used) as usize);
        }
        let maps = mappings();
        let i = maps
            .iter()
            .position(|m| m.start == low)
            .expect("the read-write part is one mapping from below the boundary");
        let m = &maps[i];
        assert_eq!(m.end, boundary + used);
        assert_ne!(low, base as u64);
        // Without glibc's header it is a reservation, not an arena; with
        // one, read back through `/proc/self/mem`, it is.
        assert_eq!(arena_start(m, maps.get(i + 1)), None);
        // SAFETY: the header lies in the read-write part, written above.
        unsafe { header.write(used) };
        assert_eq!(arena_start(m, maps.get(i + 1)), Some(boundary));
        let (arena, rest) = split_at(m, boundary);
        assert_eq!((arena.size, arena.rss), (used / 1024, used / 1024));
        assert_eq!((rest.size, rest.rss), (PAGE / 1024, PAGE / 1024));
        // SAFETY: the reservation mapped above, no longer used.
        unsafe { libc::munmap(base, reserve as libc::size_t) };
    }

    #[test]
    fn the_classes_sum_to_every_mapping() {
        // One snapshot: the other tests map and unmap as this one runs.
        let maps = mappings();
        let total = maps.iter().fold(Totals::default(), |mut t, m| {
            t.add(&m.t);
            t
        });
        let b = breakdown_of(&maps);
        for name in b.classes.keys() {
            assert!(
                name.starts_with("file:") || CLASSES.iter().any(|c| name.starts_with(c)),
                "{name} is in no class the JSON prints"
            );
        }
        let mut printed = b.sum("file:");
        for c in CLASSES {
            printed.add(&b.sum(c));
        }
        assert_eq!(printed.size, total.size);
        assert_eq!(printed.mappings, total.mappings);
    }

    #[test]
    fn attributes_from_malloc_info() {
        assert_eq!(
            attr("<total type=\"rest\" count=\"3\" size=\"40960\"/>", "size"),
            40960
        );
        assert_eq!(
            attr("<system type=\"current\" size=\"135168\"/>", "size"),
            135168
        );
        assert_eq!(attr("<x/>", "size"), 0);
    }
}
