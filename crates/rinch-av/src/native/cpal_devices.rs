//! cpal's devices: listing them for a picker, and finding one by id.
//!
//! On Linux with a sound server (PulseAudio, or PipeWire through
//! pipewire-pulse), cpal's host is its PulseAudio client (the `pulseaudio`
//! feature, see `Cargo.toml`): every sink and source, by the server's name
//! for it, the server's default flagged. That is what a browser lists
//! (#3272). The monitor sources (`<sink>.monitor`, what a sink plays) are
//! left out of the inputs, as Chrome and Firefox leave them out: they are
//! not microphones. With no server, cpal's ALSA host lists PCM names, which
//! `make_friendly` collapses to one entry per card.

use cpal::Device;
use cpal::traits::{DeviceTrait, HostTrait};

use super::cpal_audio::map_err;
use super::cpal_host::with_host;
use crate::device::{DeviceId, DeviceInfo, DeviceKind};
use crate::error::AvError;

/// The backend's own device id (a PulseAudio sink or source name such as
/// `alsa_output.pci-0000_00_1f.3.analog-stereo`, or an ALSA PCM name such
/// as `default:CARD=Webcam`), used as our `DeviceId`.
pub(super) fn device_id(device: &Device) -> String {
    device
        .id()
        .map(|id| id.id().to_string())
        .unwrap_or_else(|_| "unknown".into())
}

/// The device's display name (a sink's or source's description).
fn device_name(device: &Device) -> String {
    device
        .description()
        .map(|d| d.name().to_string())
        .unwrap_or_else(|_| "Unknown".into())
}

/// A source that monitors a sink. PulseAudio names each sink's monitor
/// `<sink name>.monitor`, and pipewire-pulse does the same; cpal does not
/// expose the server's `monitor_of_sink` field.
#[cfg(target_os = "linux")]
fn is_monitor(device: &Device) -> bool {
    device
        .id()
        .is_ok_and(|id| id.host() == cpal::HostId::PulseAudio && is_monitor_name(id.id()))
}

#[cfg(not(target_os = "linux"))]
fn is_monitor(_device: &Device) -> bool {
    false
}

fn is_monitor_name(name: &str) -> bool {
    name.ends_with(".monitor")
}

/// One device as cpal lists it.
struct Raw {
    info: DeviceInfo,
    monitor: bool,
}

/// The list a picker gets from cpal's: no monitors among the inputs, then
/// (ALSA only) one entry per card.
fn listed(raw: Vec<Raw>, kind: DeviceKind) -> Vec<DeviceInfo> {
    let raw: Vec<DeviceInfo> = raw
        .into_iter()
        .filter(|r| !(kind == DeviceKind::AudioInput && r.monitor))
        .map(|r| r.info)
        .collect();
    make_friendly(raw, kind)
}

// ── Friendly Device Names (Linux, ALSA) ──
//
// With no sound server, cpal's ALSA backend exposes raw device names like
// "hw:CARD=Webcam,DEV=0", "plughw:CARD=Webcam,DEV=0", "dsnoop:CARD=Webcam,DEV=0"
// etc. — dozens of entries per physical device. When the ALSA list has a
// "pulse" PCM (the host fell back to ALSA although a server's ALSA plugin is
// installed), we collapse these into one "System Default" + one entry per
// physical sound card with friendly names from /proc/asound/cards.
//
// The PulseAudio host's names are the server's, and on macOS/Windows
// cpal's CoreAudio/WASAPI backends already provide friendly names, so
// `make_friendly` passes those through.

/// Filter raw cpal device list to user-friendly entries.
#[cfg(target_os = "linux")]
fn make_friendly(raw: Vec<DeviceInfo>, kind: DeviceKind) -> Vec<DeviceInfo> {
    let has_pulse = raw.iter().any(|d| d.id.0 == "pulse");
    if !has_pulse {
        return raw;
    }

    let card_names = linux_card_friendly_names();
    let mut result = Vec::new();

    // "System Default" entry using the pulse device
    result.push(DeviceInfo {
        id: DeviceId("pulse".into()),
        name: "System Default".into(),
        kind,
        is_default: true,
    });

    // One entry per physical card, using `default:CARD=X` as the device ID
    // (most compatible ALSA device variant — handles sample rate conversion)
    let mut seen_cards = std::collections::HashSet::new();
    for device in &raw {
        if !device.id.0.starts_with("default:CARD=") {
            continue;
        }
        let Some(card_id) = linux_extract_card_id(&device.id.0) else {
            continue;
        };
        if !seen_cards.insert(card_id.to_string()) {
            continue;
        }
        let friendly_name = card_names
            .get(card_id)
            .cloned()
            .unwrap_or_else(|| card_id.to_string());
        result.push(DeviceInfo {
            id: device.id.clone(),
            name: friendly_name,
            kind,
            is_default: false,
        });
    }

    result
}

/// On non-Linux platforms, cpal already provides friendly device names.
#[cfg(not(target_os = "linux"))]
fn make_friendly(raw: Vec<DeviceInfo>, _kind: DeviceKind) -> Vec<DeviceInfo> {
    raw
}

/// Parse `/proc/asound/cards` to map ALSA card IDs to friendly names.
/// Returns a map of card_id (e.g. "Webcam") → friendly name (e.g. "NexiGo N60 FHD Webcam").
#[cfg(target_os = "linux")]
fn linux_card_friendly_names() -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    let Ok(contents) = std::fs::read_to_string("/proc/asound/cards") else {
        return map;
    };
    // Format: " 1 [Webcam         ]: USB-Audio - NexiGo N60 FHD Webcam"
    for line in contents.lines() {
        let line = line.trim();
        if let Some(bracket_start) = line.find('[')
            && let Some(bracket_end) = line.find(']')
        {
            let card_id = line[bracket_start + 1..bracket_end].trim().to_string();
            if let Some(dash_pos) = line.find(" - ") {
                let friendly = line[dash_pos + 3..].trim().to_string();
                if !friendly.is_empty() {
                    map.insert(card_id, friendly);
                }
            }
        }
    }
    map
}

/// Extract the ALSA card ID from a device name like "default:CARD=Webcam".
#[cfg(target_os = "linux")]
fn linux_extract_card_id(alsa_name: &str) -> Option<&str> {
    let idx = alsa_name.find("CARD=")?;
    let rest = &alsa_name[idx + 5..];
    Some(rest.split(',').next().unwrap_or(rest))
}

// ── Device Enumeration ──

fn raw_list(
    devices: impl Iterator<Item = Device>,
    default: Option<Device>,
    kind: DeviceKind,
) -> Vec<Raw> {
    let default_id = default.map(|d| device_id(&d));
    devices
        .map(|device| {
            let id = device_id(&device);
            Raw {
                monitor: is_monitor(&device),
                info: DeviceInfo {
                    is_default: default_id.as_deref() == Some(&id),
                    id: DeviceId(id),
                    name: device_name(&device),
                    kind,
                },
            }
        })
        .collect()
}

/// Enumerate output devices with friendly names.
pub(crate) fn enumerate_output_devices() -> Result<Vec<DeviceInfo>, AvError> {
    let raw = with_host(|host| {
        let devices = host.output_devices()?;
        Ok(raw_list(
            devices,
            host.default_output_device(),
            DeviceKind::AudioOutput,
        ))
    })
    .map_err(map_err)?;
    Ok(listed(raw, DeviceKind::AudioOutput))
}

/// Enumerate input devices with friendly names (no sink monitors).
pub(crate) fn enumerate_input_devices() -> Result<Vec<DeviceInfo>, AvError> {
    let raw = with_host(|host| {
        let devices = host.input_devices()?;
        Ok(raw_list(
            devices,
            host.default_input_device(),
            DeviceKind::AudioInput,
        ))
    })
    .map_err(map_err)?;
    Ok(listed(raw, DeviceKind::AudioInput))
}

// ── Device Lookup ──

/// Find a specific output device by ID.
pub(crate) fn get_output_device(device_id: &DeviceId) -> Result<Device, AvError> {
    with_host(|host| {
        Ok(host
            .output_devices()?
            .find(|d| self::device_id(d) == device_id.0))
    })
    .map_err(map_err)?
    .ok_or_else(|| AvError::DeviceNotFound(device_id.0.clone()))
}

/// Find a specific input device by ID.
pub(crate) fn get_input_device(device_id: &DeviceId) -> Result<Device, AvError> {
    with_host(|host| {
        Ok(host
            .input_devices()?
            .find(|d| self::device_id(d) == device_id.0))
    })
    .map_err(map_err)?
    .ok_or_else(|| AvError::DeviceNotFound(device_id.0.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PipeWire desktop's sources, as its PulseAudio server lists them:
    /// each sink's monitor beside the real microphones.
    fn pulse_sources() -> Vec<Raw> {
        let src = |id: &str, name: &str, default: bool| Raw {
            info: DeviceInfo {
                id: DeviceId(id.into()),
                name: name.into(),
                kind: DeviceKind::AudioInput,
                is_default: default,
            },
            monitor: is_monitor_name(id),
        };
        vec![
            src(
                "alsa_output.pci-0000_00_1f.3.analog-stereo.monitor",
                "Monitor of Built-in Audio Analog Stereo",
                false,
            ),
            src(
                "alsa_input.pci-0000_00_1f.3.analog-stereo",
                "Built-in Audio Analog Stereo",
                false,
            ),
            src(
                "alsa_output.usb-Acme_Headset-00.analog-stereo.monitor",
                "Monitor of Acme Headset",
                false,
            ),
            src(
                "alsa_input.usb-Acme_Headset-00.mono-fallback",
                "Acme Headset Mono",
                true,
            ),
        ]
    }

    #[test]
    fn every_source_but_the_monitors_is_an_input() {
        let list = listed(pulse_sources(), DeviceKind::AudioInput);
        let got: Vec<(&str, &str, bool)> = list
            .iter()
            .map(|d| (d.id.0.as_str(), d.name.as_str(), d.is_default))
            .collect();
        assert_eq!(
            got,
            [
                (
                    "alsa_input.pci-0000_00_1f.3.analog-stereo",
                    "Built-in Audio Analog Stereo",
                    false
                ),
                (
                    "alsa_input.usb-Acme_Headset-00.mono-fallback",
                    "Acme Headset Mono",
                    true
                ),
            ]
        );
    }

    #[test]
    fn every_sink_is_an_output() {
        let sink = |id: &str, default: bool| Raw {
            info: DeviceInfo {
                id: DeviceId(id.into()),
                name: id.into(),
                kind: DeviceKind::AudioOutput,
                is_default: default,
            },
            monitor: false,
        };
        let list = listed(
            vec![sink("speakers", false), sink("headset", true)],
            DeviceKind::AudioOutput,
        );
        let ids: Vec<&str> = list.iter().map(|d| d.id.0.as_str()).collect();
        assert_eq!(ids, ["speakers", "headset"]);
        assert!(list[1].is_default);
    }

    #[test]
    fn monitor_names() {
        assert!(is_monitor_name("alsa_output.x.analog-stereo.monitor"));
        assert!(!is_monitor_name("alsa_input.x.analog-stereo"));
        assert!(!is_monitor_name("monitor"));
    }
}
