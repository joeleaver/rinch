//! The two SPA pods the capture needs, written and read here: the stream's
//! `EnumFormat` offer, and the negotiated `Format`'s picture format and
//! size. libspa's pod builder and parser are inline functions in its
//! headers, so a client that does not compile them (#3325, #3326) writes
//! the format itself. It is plain: each pod is a `u32` size, a `u32` type
//! and a body padded to 8 bytes, in native byte order.

/// `enum spa_type`: the pod types used.
const SPA_TYPE_ID: u32 = 3;
const SPA_TYPE_RECTANGLE: u32 = 10;
const SPA_TYPE_OBJECT: u32 = 15;
const SPA_TYPE_CHOICE: u32 = 19;
/// `SPA_TYPE_OBJECT_Format`.
const SPA_TYPE_OBJECT_FORMAT: u32 = 0x40003;
/// `enum spa_choice_type`.
const SPA_CHOICE_NONE: u32 = 0;
const SPA_CHOICE_ENUM: u32 = 3;

/// `enum spa_param_type`.
pub(super) const SPA_PARAM_ENUM_FORMAT: u32 = 3;
pub(super) const SPA_PARAM_FORMAT: u32 = 4;

/// `enum spa_format` keys.
const SPA_FORMAT_MEDIA_TYPE: u32 = 1;
const SPA_FORMAT_MEDIA_SUBTYPE: u32 = 2;
const SPA_FORMAT_VIDEO_FORMAT: u32 = 0x20001;
const SPA_FORMAT_VIDEO_SIZE: u32 = 0x20003;
/// `SPA_MEDIA_TYPE_video`, `SPA_MEDIA_SUBTYPE_raw`.
const SPA_MEDIA_TYPE_VIDEO: u32 = 2;
const SPA_MEDIA_SUBTYPE_RAW: u32 = 1;

/// `enum spa_video_format`: the three the capture takes.
const SPA_VIDEO_FORMAT_RGBX: u32 = 7;
const SPA_VIDEO_FORMAT_BGRX: u32 = 8;
const SPA_VIDEO_FORMAT_RGBA: u32 = 11;

/// The picture formats the capture converts, as the portal names them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::upper_case_acronyms)]
pub(super) enum NegotiatedFormat {
    #[default]
    Unknown,
    BGRx,
    RGBA,
    RGBx,
}

/// The negotiated format's picture: its pixel format and size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct FormatInfo {
    pub width: u32,
    pub height: u32,
    pub format: NegotiatedFormat,
}

/// A pod as `u64` words, so it is 8-byte aligned as libpipewire reads it.
pub(super) struct PodBuf(Vec<u64>);

impl PodBuf {
    pub(super) fn as_ptr(&self) -> *const u8 {
        self.0.as_ptr().cast()
    }

    #[cfg(test)]
    fn words(&self) -> Vec<u32> {
        self.0
            .iter()
            .flat_map(|w| {
                let b = w.to_ne_bytes();
                [
                    u32::from_ne_bytes([b[0], b[1], b[2], b[3]]),
                    u32::from_ne_bytes([b[4], b[5], b[6], b[7]]),
                ]
            })
            .collect()
    }
}

/// The capture's offer: raw video, BGRx (the portal's usual) or RGBA or
/// RGBx; the size and rate left to the source.
pub(super) fn enum_format() -> PodBuf {
    let id = |v: u32| [4, SPA_TYPE_ID, v, 0];
    let mut body = vec![SPA_TYPE_OBJECT_FORMAT, SPA_PARAM_ENUM_FORMAT];
    body.extend([SPA_FORMAT_MEDIA_TYPE, 0]);
    body.extend(id(SPA_MEDIA_TYPE_VIDEO));
    body.extend([SPA_FORMAT_MEDIA_SUBTYPE, 0]);
    body.extend(id(SPA_MEDIA_SUBTYPE_RAW));
    // A choice of ids: the default first, then the alternatives.
    let values = [
        SPA_VIDEO_FORMAT_BGRX,
        SPA_VIDEO_FORMAT_BGRX,
        SPA_VIDEO_FORMAT_RGBA,
        SPA_VIDEO_FORMAT_RGBX,
    ];
    let mut choice = vec![SPA_CHOICE_ENUM, 0, 4, SPA_TYPE_ID];
    choice.extend(values);
    pad(&mut choice);
    body.extend([SPA_FORMAT_VIDEO_FORMAT, 0]);
    body.extend([(choice.len() * 4) as u32, SPA_TYPE_CHOICE]);
    body.extend(choice);
    let mut pod = vec![(body.len() * 4) as u32, SPA_TYPE_OBJECT];
    pod.extend(body);
    pad(&mut pod);
    PodBuf(
        pod.as_chunks::<2>()
            .0
            .iter()
            .map(|&[lo, hi]| {
                let (lo, hi) = (lo.to_ne_bytes(), hi.to_ne_bytes());
                u64::from_ne_bytes([lo[0], lo[1], lo[2], lo[3], hi[0], hi[1], hi[2], hi[3]])
            })
            .collect(),
    )
}

/// Pad a run of `u32` words to a multiple of 8 bytes.
fn pad(words: &mut Vec<u32>) {
    if words.len() % 2 == 1 {
        words.push(0);
    }
}

/// Read a native-order `u32` at `at`, if it is there.
fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let b = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_ne_bytes([b[0], b[1], b[2], b[3]]))
}

/// A pod's value as its type and body, looking through a `None` choice
/// (one value, which a format may wrap a fixed value in).
fn value(bytes: &[u8]) -> Option<(u32, &[u8])> {
    let size = word(bytes, 0)? as usize;
    let ty = word(bytes, 4)?;
    let body = bytes.get(8..8usize.checked_add(size)?)?;
    if ty != SPA_TYPE_CHOICE {
        return Some((ty, body));
    }
    // choice body: type, flags, then the child pod's size and type, then
    // the values, each the child's size.
    let (kind, child_size, child_type) = (word(body, 0)?, word(body, 8)?, word(body, 12)?);
    if kind != SPA_CHOICE_NONE {
        return None;
    }
    Some((
        child_type,
        body.get(16..16usize.checked_add(child_size as usize)?)?,
    ))
}

/// The picture format and size of a negotiated `Format` pod, read from the
/// `size` bytes at `pod`. What is missing or not understood stays at its
/// default (`Unknown`, 0×0), which the capture treats as "no frames yet".
pub(super) fn parse_video_format(bytes: &[u8]) -> FormatInfo {
    let mut info = FormatInfo::default();
    let Some((SPA_TYPE_OBJECT, body)) = value(bytes) else {
        return info;
    };
    if word(body, 0) != Some(SPA_TYPE_OBJECT_FORMAT) {
        return info;
    }
    // Properties after the object's type and id: key, flags, value pod.
    let mut at = 8;
    while let (Some(key), Some(size)) = (word(body, at), word(body, at + 8)) {
        let Some(prop) = body.get(at + 8..) else {
            break;
        };
        match (key, value(prop)) {
            (SPA_FORMAT_VIDEO_FORMAT, Some((SPA_TYPE_ID, v))) => {
                info.format = match word(v, 0) {
                    Some(SPA_VIDEO_FORMAT_BGRX) => NegotiatedFormat::BGRx,
                    Some(SPA_VIDEO_FORMAT_RGBA) => NegotiatedFormat::RGBA,
                    Some(SPA_VIDEO_FORMAT_RGBX) => NegotiatedFormat::RGBx,
                    _ => NegotiatedFormat::Unknown,
                };
            }
            (SPA_FORMAT_VIDEO_SIZE, Some((SPA_TYPE_RECTANGLE, v))) => {
                if let (Some(w), Some(h)) = (word(v, 0), word(v, 4)) {
                    (info.width, info.height) = (w, h);
                }
            }
            _ => {}
        }
        // Past the key, flags, the value's header and its padded body.
        // A size near `u32::MAX` would overflow on a 32-bit target: stop.
        let Some(next) = (size as usize)
            .checked_next_multiple_of(8)
            .and_then(|body| body.checked_add(16))
            .and_then(|step| at.checked_add(step))
        else {
            break;
        };
        at = next;
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What pipewire-rs 0.8's `PodSerializer` wrote for the same offer: the
    /// capture's `EnumFormat` before #3325, recorded as the oracle.
    const PIPEWIRE_RS_ENUM_FORMAT: [u32; 28] = [
        0x68, 0xf, 0x40003, 0x3, 0x1, 0x0, 0x4, 0x3, 0x2, 0x0, 0x2, 0x0, 0x4, 0x3, 0x1, 0x0,
        0x20001, 0x0, 0x20, 0x13, 0x3, 0x0, 0x4, 0x3, 0x8, 0x8, 0xb, 0x7,
    ];

    /// pipewire-rs 0.8's serialization of a negotiated `Format`: RGBx,
    /// 1920×1080, a 0/1 framerate and a max framerate choice (a range of
    /// fractions), so the parser walks past values it does not read.
    const PIPEWIRE_RS_FORMAT: [u32; 48] = [
        0xb8, 0xf, 0x40003, 0x4, 0x1, 0x0, 0x4, 0x3, 0x2, 0x0, 0x2, 0x0, 0x4, 0x3, 0x1, 0x0,
        0x20001, 0x0, 0x4, 0x3, 0x7, 0x0, 0x20003, 0x0, 0x8, 0xa, 0x780, 0x438, 0x20004, 0x0, 0x8,
        0xb, 0x0, 0x1, 0x20005, 0x0, 0x28, 0x13, 0x1, 0x0, 0x8, 0xb, 0x3c, 0x1, 0x1, 0x1, 0x3c,
        0x1,
    ];

    fn bytes(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_ne_bytes()).collect()
    }

    #[test]
    fn the_offer_is_what_pipewire_rs_wrote() {
        assert_eq!(enum_format().words(), PIPEWIRE_RS_ENUM_FORMAT);
    }

    #[test]
    fn a_negotiated_format_is_read() {
        let info = parse_video_format(&bytes(&PIPEWIRE_RS_FORMAT));
        assert_eq!(
            info,
            FormatInfo {
                width: 1920,
                height: 1080,
                format: NegotiatedFormat::RGBx,
            }
        );
    }

    #[test]
    fn a_fixed_value_in_a_none_choice_is_read() {
        // The size property's value as a `None` choice holding one
        // rectangle, and the format as BGRx.
        let mut w = vec![0, 0xf, 0x40003, 0x4];
        w.extend([0x20001, 0, 4, 3, 8, 0]);
        w.extend([0x20003, 0, 24, 0x13, 0, 0, 8, 0xa, 640, 480]);
        w[0] = ((w.len() - 2) * 4) as u32;
        let info = parse_video_format(&bytes(&w));
        assert_eq!((info.width, info.height), (640, 480));
        assert_eq!(info.format, NegotiatedFormat::BGRx);
    }

    #[test]
    fn a_truncated_or_foreign_pod_reads_as_nothing() {
        let full = bytes(&PIPEWIRE_RS_FORMAT);
        // Shorter than its header says: not read at all.
        let cut = parse_video_format(&full[..26 * 4]);
        assert_eq!(cut.format, NegotiatedFormat::Unknown);
        assert_eq!((cut.width, cut.height), (0, 0));
        assert_eq!(parse_video_format(&[]), FormatInfo::default());
        // Not a Format object.
        let mut other = PIPEWIRE_RS_FORMAT;
        other[2] = 0x40001;
        assert_eq!(parse_video_format(&bytes(&other)), FormatInfo::default());
    }
}
