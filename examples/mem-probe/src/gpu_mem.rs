//! GPU memory of this process, from outside wgpu and from inside it.
//!
//! - **DRM fdinfo** (`/proc/self/fdinfo/N` of each open DRM device file):
//!   what the kernel driver charges this process, per device and per DRM
//!   client: `drm-memory-vram`/`drm-memory-gtt` (amdgpu's resident buffer
//!   objects) and the `drm-total-*`/`drm-resident-*` keys newer kernels
//!   add. Swap images, the driver's own buffers and wgpu's allocations are
//!   all in here.
//! - **wgpu's allocator report** (`Device::generate_allocator_report` on the
//!   device rinch publishes, `rinch::gpu_handle`): every live allocation wgpu
//!   made, named by the resource's label, and the memory blocks they are
//!   sub-allocated from. Swap images and the driver's own memory are not.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// One DRM client's memory keys (KiB), by device (`drm-pdev`).
#[derive(Clone, Debug, Default)]
pub struct DrmClient {
    pub pdev: String,
    pub driver: String,
    pub client_id: String,
    /// Every memory key ([`is_memory_key`]), in KiB.
    pub kib: BTreeMap<String, u64>,
}

/// The process's DRM clients: one per open device file description, so
/// several fds sharing one client id are counted once.
pub fn drm_clients() -> Vec<DrmClient> {
    let mut clients: BTreeMap<(String, String), DrmClient> = BTreeMap::new();
    let Ok(fds) = std::fs::read_dir("/proc/self/fd") else {
        return Vec::new();
    };
    for fd in fds.flatten() {
        let Ok(target) = std::fs::read_link(fd.path()) else {
            continue;
        };
        if !target.to_string_lossy().starts_with("/dev/dri/") {
            continue;
        }
        let info_path = format!("/proc/self/fdinfo/{}", fd.file_name().to_string_lossy());
        let Ok(info) = std::fs::read_to_string(info_path) else {
            continue;
        };
        let mut client = DrmClient::default();
        for line in info.lines() {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            match key {
                "drm-pdev" => client.pdev = value.to_string(),
                "drm-driver" => client.driver = value.to_string(),
                "drm-client-id" => client.client_id = value.to_string(),
                _ if is_memory_key(key) => {
                    if let Some(kib) = parse_size_kib(value) {
                        client.kib.insert(key.to_string(), kib);
                    }
                }
                _ => {}
            }
        }
        if client.client_id.is_empty() {
            continue;
        }
        clients
            .entry((client.pdev.clone(), client.client_id.clone()))
            .or_insert(client);
    }
    clients.into_values().collect()
}

/// Whether an fdinfo key is an amount of memory. The DRM usage stats
/// (`drm-usage-stats.rst`) give memory as `drm-memory-<region>` and
/// `drm-{total,shared,resident,purgeable,active}-<region>`, a unitless value
/// being bytes; amdgpu adds `amd-memory-*`, `amd-evicted-*` and
/// `amd-requested-*`, in KiB. Every other key is not memory: `drm-engine-*`
/// is nanoseconds and `drm-cycles-*` and `drm-total-cycles-*` (xe, i915) are
/// cycles, and those values, unitless too, would read as bytes.
fn is_memory_key(key: &str) -> bool {
    if key.starts_with("drm-total-cycles-") {
        return false;
    }
    [
        "drm-memory-",
        "drm-total-",
        "drm-shared-",
        "drm-resident-",
        "drm-purgeable-",
        "drm-active-",
        "amd-memory-",
        "amd-evicted-",
        "amd-requested-",
    ]
    .iter()
    .any(|p| key.starts_with(p))
}

/// `"12345 KiB"` / `"3 MiB"` / `"512"` (bytes) as KiB.
fn parse_size_kib(value: &str) -> Option<u64> {
    let mut it = value.split_whitespace();
    let n: u64 = it.next()?.parse().ok()?;
    match it.next() {
        None => Some(n / 1024),
        Some("KiB") => Some(n),
        Some("MiB") => Some(n * 1024),
        Some("GiB") => Some(n * 1024 * 1024),
        Some(_) => None,
    }
}

/// The sum of `key` over every client (KiB), as JSON: `null` where no client
/// reports it (no DRM device open, the software renderer, or a driver that
/// names its memory otherwise), not a 0 that reads as a measurement.
pub fn drm_sum_json(clients: &[DrmClient], key: &str) -> String {
    let mut values = clients.iter().filter_map(|c| c.kib.get(key)).peekable();
    if values.peek().is_none() {
        return "null".into();
    }
    values.sum::<u64>().to_string()
}

/// The DRM clients as a JSON array.
pub fn drm_json(clients: &[DrmClient]) -> String {
    let mut o = String::from("[");
    for (i, c) in clients.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        let _ = write!(
            o,
            "{{\"pdev\":\"{}\",\"driver\":\"{}\",\"client\":\"{}\"",
            c.pdev, c.driver, c.client_id
        );
        for (k, v) in &c.kib {
            let _ = write!(o, ",\"{k}\":{v}");
        }
        o.push('}');
    }
    o.push(']');
    o
}

/// wgpu's allocator report on rinch's device, summarised: totals (KiB), the
/// blocks, and the allocations grouped by label. `None` without a device
/// (the software renderer) or a backend that does not report.
pub struct AllocSummary {
    pub allocated_kib: u64,
    pub reserved_kib: u64,
    pub blocks: usize,
    /// Label → (count, KiB), largest first.
    pub by_label: Vec<(String, usize, u64)>,
}

pub fn alloc_summary() -> Option<AllocSummary> {
    let handle = rinch::prelude::gpu_handle()?;
    let report = handle.device.generate_allocator_report()?;
    let mut by_label: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    for a in &report.allocations {
        let e = by_label.entry(a.name.clone()).or_default();
        e.0 += 1;
        e.1 += a.size;
    }
    let mut by_label: Vec<(String, usize, u64)> = by_label
        .into_iter()
        .map(|(name, (n, bytes))| (name, n, bytes.div_ceil(1024)))
        .collect();
    by_label.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    Some(AllocSummary {
        allocated_kib: report.total_allocated_bytes / 1024,
        reserved_kib: report.total_reserved_bytes / 1024,
        blocks: report.blocks.len(),
        by_label,
    })
}

impl AllocSummary {
    /// Totals only.
    pub fn totals_json(&self) -> String {
        format!(
            "\"wgpu_allocated_kb\":{},\"wgpu_reserved_kb\":{},\"wgpu_blocks\":{}",
            self.allocated_kib, self.reserved_kib, self.blocks
        )
    }

    /// Every label with its count and KiB.
    pub fn labels_json(&self) -> String {
        let mut o = String::from("[");
        for (i, (name, n, kib)) in self.by_label.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            let _ = write!(o, "[{},{n},{kib}]", json_str(name));
        }
        o.push(']');
        o
    }
}

/// `s` as a JSON string.
pub fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_in_fdinfo_units() {
        assert_eq!(parse_size_kib("69632 KiB"), Some(69632));
        assert_eq!(parse_size_kib("3 MiB"), Some(3072));
        assert_eq!(parse_size_kib("2048"), Some(2));
        assert_eq!(parse_size_kib("0000:03:00.0"), None);
    }

    #[test]
    fn only_memory_keys_are_sizes() {
        for key in [
            "drm-memory-vram",
            "drm-memory-gtt",
            "drm-total-system0",
            "drm-resident-vram0",
            "drm-shared-gtt",
            "drm-purgeable-vram0",
            "drm-active-gtt",
            "amd-memory-visible-vram",
            "amd-evicted-vram",
            "amd-requested-gtt",
        ] {
            assert!(is_memory_key(key), "{key}");
        }
        for key in [
            "drm-engine-gfx",
            "drm-cycles-rcs",
            "drm-total-cycles-rcs",
            "drm-engine-capacity-vcs",
            "drm-maxfreq-gt0",
            "drm-client-id",
            "amd-something-else",
        ] {
            assert!(!is_memory_key(key), "{key}");
        }
    }

    fn client(kib: &[(&str, u64)]) -> DrmClient {
        DrmClient {
            kib: kib.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            ..DrmClient::default()
        }
    }

    #[test]
    fn a_key_no_client_reports_is_null() {
        assert_eq!(drm_sum_json(&[], "drm-memory-vram"), "null");
        let clients = [
            client(&[("drm-memory-vram", 0)]),
            client(&[("drm-memory-gtt", 7)]),
        ];
        assert_eq!(drm_sum_json(&clients, "drm-memory-vram"), "0");
        assert_eq!(drm_sum_json(&clients, "drm-memory-gtt"), "7");
        assert_eq!(drm_sum_json(&clients, "drm-memory-cpu"), "null");
    }
}
