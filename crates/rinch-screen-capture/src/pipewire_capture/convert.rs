//! A screencast buffer to tightly packed RGBA8.

use super::pod::{FormatInfo, NegotiatedFormat};

/// Convert raw pixel data to RGBA based on the negotiated format. `stride`
/// is the chunk's bytes per row (0 or less than a row: tightly packed); a
/// window's buffer often pads its rows.
pub(super) fn convert_to_rgba(raw: &[u8], info: &FormatInfo, stride: i32) -> Vec<u8> {
    let (w, h) = (info.width as usize, info.height as usize);
    let row = w * 4;
    let stride = usize::try_from(stride).unwrap_or(0).max(row);
    if h == 0 || raw.len() < stride * (h - 1) + row {
        return Vec::new();
    }
    let mut rgba = Vec::with_capacity(row * h);
    for y in 0..h {
        let src = &raw[y * stride..y * stride + row];
        match info.format {
            NegotiatedFormat::RGBA => rgba.extend_from_slice(src),
            // BGRx (and an unknown format, read as the portal's default):
            // swap B and R; the x byte is padding, not alpha.
            NegotiatedFormat::BGRx | NegotiatedFormat::Unknown => {
                for px in src.as_chunks::<4>().0 {
                    rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
                }
            }
            NegotiatedFormat::RGBx => {
                for px in src.as_chunks::<4>().0 {
                    rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
                }
            }
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(format: NegotiatedFormat) -> FormatInfo {
        FormatInfo {
            width: 2,
            height: 2,
            format,
        }
    }

    #[test]
    fn padded_rows_are_read_by_their_stride() {
        // Two BGRx pixels a row, rows padded to 12 bytes (4 of junk).
        let raw = [
            1, 2, 3, 0, 4, 5, 6, 0, 99, 99, 99, 99, //
            7, 8, 9, 0, 10, 11, 12, 0, 99, 99, 99, 99,
        ];
        let got = convert_to_rgba(&raw, &info(NegotiatedFormat::BGRx), 12);
        assert_eq!(
            got,
            [3, 2, 1, 255, 6, 5, 4, 255, 9, 8, 7, 255, 12, 11, 10, 255]
        );
        // The last row need not carry its padding.
        assert_eq!(
            convert_to_rgba(&raw[..20], &info(NegotiatedFormat::BGRx), 12).len(),
            16
        );
        // Short of the last row: nothing.
        assert!(convert_to_rgba(&raw[..19], &info(NegotiatedFormat::BGRx), 12).is_empty());
    }

    #[test]
    fn a_zero_stride_is_tightly_packed() {
        let raw: Vec<u8> = (0..16).collect();
        assert_eq!(convert_to_rgba(&raw, &info(NegotiatedFormat::RGBA), 0), raw);
        let x = convert_to_rgba(&raw, &info(NegotiatedFormat::RGBx), 0);
        assert_eq!(&x[..4], &[0, 1, 2, 255]);
    }
}
