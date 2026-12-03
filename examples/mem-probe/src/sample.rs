//! One memory sample of this process: the heap as the app asked for it
//! ([`crate::heap`]), what glibc holds for it (`mallinfo2`), and what the
//! kernel says is resident (`/proc/self/status`, `/proc/self/smaps`).

use std::fmt::Write as _;

/// Kibibytes, as `/proc` reports them; bytes are turned into these too.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sample {
    /// Live heap, from the counting allocator (or dhat).
    pub heap_kb: u64,
    /// The heap's high-water mark since the phase began.
    pub heap_peak_kb: u64,
    /// glibc: bytes in use in its arenas plus its mmapped chunks.
    pub malloc_used_kb: u64,
    /// glibc: free bytes it keeps in its arenas (not returned to the OS).
    pub malloc_free_kb: u64,
    /// glibc: bytes it has in mmapped chunks (large allocations).
    pub malloc_mmap_kb: u64,
    pub rss_kb: u64,
    /// Resident high-water mark since the phase began (`clear_refs` 5).
    pub hwm_kb: u64,
    pub rss_anon_kb: u64,
    pub rss_file_kb: u64,
    pub rss_shmem_kb: u64,
    /// Resident in mappings of a GPU device file (`/dev/dri/*`, amdgpu
    /// buffer objects): the driver's buffers the CPU maps.
    pub gpu_mapped_kb: u64,
    /// The glyph-mask atlas of this thread (both painters draw from it): its
    /// accounted bytes, the masks it holds and its runs (one per font, size,
    /// hinting, synthesis and LCD mode).
    pub atlas_kb: u64,
    pub atlas_masks: u64,
    pub atlas_runs: u64,
}

impl Sample {
    pub fn now() -> Sample {
        let (heap, peak) = crate::heap::live_and_peak();
        // SAFETY: mallinfo2 only reads glibc's own counters.
        let mi = unsafe { libc::mallinfo2() };
        let mut s = Sample {
            heap_kb: (heap / 1024) as u64,
            heap_peak_kb: (peak / 1024) as u64,
            malloc_used_kb: ((mi.uordblks + mi.hblkhd) / 1024) as u64,
            malloc_free_kb: (mi.fordblks / 1024) as u64,
            malloc_mmap_kb: (mi.hblkhd / 1024) as u64,
            ..Sample::default()
        };
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        for line in status.lines() {
            let mut it = line.split_whitespace();
            let (Some(key), Some(v)) = (it.next(), it.next()) else {
                continue;
            };
            let v: u64 = v.parse().unwrap_or(0);
            match key {
                "VmRSS:" => s.rss_kb = v,
                "VmHWM:" => s.hwm_kb = v,
                "RssAnon:" => s.rss_anon_kb = v,
                "RssFile:" => s.rss_file_kb = v,
                "RssShmem:" => s.rss_shmem_kb = v,
                _ => {}
            }
        }
        s.gpu_mapped_kb = gpu_mapped_kb();
        {
            let atlas = rinch_dom::paint::glyph_atlas::thread_atlas();
            let atlas = atlas.borrow();
            s.atlas_kb = (atlas.bytes() / 1024) as u64;
            s.atlas_masks = atlas.len() as u64;
            s.atlas_runs = atlas.run_keys().len() as u64;
        }
        s
    }

    /// Starts a new phase: the heap's and the kernel's high-water marks
    /// restart at what is live now.
    pub fn reset_peaks() {
        crate::heap::reset_peak();
        // "5" resets VmHWM to the current RSS (proc(5), clear_refs).
        let _ = std::fs::write("/proc/self/clear_refs", "5");
    }

    pub fn json(&self) -> String {
        let mut o = String::new();
        let _ = write!(
            o,
            "\"heap_kb\":{},\"heap_peak_kb\":{},\"malloc_used_kb\":{},\"malloc_free_kb\":{},\
             \"malloc_mmap_kb\":{},\"rss_kb\":{},\"hwm_kb\":{},\"rss_anon_kb\":{},\
             \"rss_file_kb\":{},\"rss_shmem_kb\":{},\"gpu_mapped_kb\":{},\"atlas_kb\":{},\
             \"atlas_masks\":{},\"atlas_runs\":{}",
            self.heap_kb,
            self.heap_peak_kb,
            self.malloc_used_kb,
            self.malloc_free_kb,
            self.malloc_mmap_kb,
            self.rss_kb,
            self.hwm_kb,
            self.rss_anon_kb,
            self.rss_file_kb,
            self.rss_shmem_kb,
            self.gpu_mapped_kb,
            self.atlas_kb,
            self.atlas_masks,
            self.atlas_runs
        );
        o
    }
}

/// Resident kB of mappings backed by a DRM device or a driver buffer object.
fn gpu_mapped_kb() -> u64 {
    let smaps = std::fs::read_to_string("/proc/self/smaps").unwrap_or_default();
    let mut total = 0;
    let mut gpu = false;
    for line in smaps.lines() {
        let first = line.split_whitespace().next().unwrap_or("");
        if first.contains('-') && first.chars().next().is_some_and(|c| c.is_ascii_hexdigit()) {
            gpu = line.contains("/dev/dri") || line.contains("amdgpu") || line.contains("drm mm");
        } else if gpu && first == "Rss:" {
            total += line
                .split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
        }
    }
    total
}

/// Gives glibc's free memory back to the OS; returns the RSS freed in kB.
/// Used once at the end of a run to show how much RSS was only the
/// allocator's retained free memory.
pub fn trim() -> i64 {
    let before = Sample::now().rss_kb as i64;
    // SAFETY: malloc_trim is safe to call at any time.
    unsafe { libc::malloc_trim(0) };
    before - Sample::now().rss_kb as i64
}
