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
//! - `arena`: anonymous memory starting on a 64 MiB boundary, which is how
//!   glibc maps the heap of each thread's secondary arena.
//! - `stack`: anonymous memory right above a one-page `---p` guard, which is
//!   how a thread's stack is mapped; the main stack is `[stack]`.
//! - `dri`: mappings of a `/dev/dri` device (GPU buffers the CPU maps).
//! - `shmem`: `memfd:`, SysV and deleted shared files (Wayland buffers,
//!   the driver's shared memory).
//! - `anon`: any other anonymous mapping (glibc's mmapped chunks, the
//!   driver's own anonymous mappings).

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
    if m.start.is_multiple_of(ARENA_ALIGN) {
        return "arena".into();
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

/// The resident memory by class (see the module docs); files by name.
pub struct Breakdown {
    pub classes: BTreeMap<String, Totals>,
}

pub fn breakdown() -> Breakdown {
    let maps = mappings();
    let mut classes: BTreeMap<String, Totals> = BTreeMap::new();
    for (i, m) in maps.iter().enumerate() {
        let prev = i.checked_sub(1).map(|j| &maps[j]);
        classes.entry(class(m, prev)).or_default().add(&m.t);
    }
    Breakdown { classes }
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

    /// The classes' totals, then the `top` files with the most resident.
    pub fn json(&self, top: usize) -> String {
        let mut o = String::from("{");
        let mut first = true;
        for name in ["heap", "arena", "stack", "anon", "dri", "shmem", "reserved"] {
            if !first {
                o.push(',');
            }
            first = false;
            let _ = write!(o, "\"{name}\":{}", self.sum(name).json());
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
/// system and the bytes it holds free (fastbins plus the rest).
#[derive(Clone, Copy, Debug, Default)]
pub struct Arena {
    pub system_kib: u64,
    pub free_kib: u64,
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

pub fn arenas_json(arenas: &[Arena]) -> String {
    let system: u64 = arenas.iter().map(|a| a.system_kib).sum();
    let free: u64 = arenas.iter().map(|a| a.free_kib).sum();
    let mut o = format!(
        "{{\"count\":{},\"system_kb\":{system},\"free_kb\":{free},\"each\":[",
        arenas.len()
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
