//! The size of the buffer a frame is rendered into, checked before anything
//! is allocated.
//!
//! The size is whatever the file claims, after its aspect ratio is applied: a
//! one-pixel video with a pixel aspect of 65535:1 is a wide one.

use crate::options::UntrustedOptions;

/// A frame size that is safe to allocate and to hand to mpv.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FrameSize {
    pub width: u32,
    pub height: u32,
    /// `width * height * 4`.
    pub bytes: usize,
}

/// What sizes a player accepts.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FrameLimits {
    max_side: u32,
    max_pixels: u64,
}

impl FrameLimits {
    /// A trusted player's: any size that can be expressed. mpv takes the sides
    /// as C `int`s.
    pub const NONE: Self = Self {
        max_side: i32::MAX as u32,
        max_pixels: u64::MAX,
    };

    pub fn untrusted(options: &UntrustedOptions) -> Self {
        Self {
            max_side: options.max_side.min(Self::NONE.max_side),
            max_pixels: options.max_pixels.into(),
        }
    }

    /// The buffer for a frame of `width` x `height`, or `None` if the size is
    /// not positive, over the limits, or too big for the address space.
    pub fn check(&self, width: i64, height: i64) -> Option<FrameSize> {
        let side = |n: i64| {
            u32::try_from(n)
                .ok()
                .filter(|&n| n > 0 && n <= self.max_side)
        };
        let (width, height) = (side(width)?, side(height)?);
        // Two u32 cannot overflow a u64.
        let pixels = u64::from(width) * u64::from(height);
        if pixels > self.max_pixels {
            return None;
        }
        // A Rust allocation is at most isize::MAX bytes.
        let bytes = isize::try_from(pixels.checked_mul(4)?).ok()? as usize;
        Some(FrameSize {
            width,
            height,
            bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits(side: u32, pixels: u32) -> FrameLimits {
        FrameLimits::untrusted(&UntrustedOptions::new().max_side(side).max_pixels(pixels))
    }

    #[test]
    fn the_limits_are_inclusive() {
        let l = limits(100, 5000);
        assert_eq!(
            l.check(100, 50),
            Some(FrameSize {
                width: 100,
                height: 50,
                bytes: 20_000
            })
        );
        assert_eq!(l.check(101, 1), None, "side");
        assert_eq!(l.check(1, 101), None, "side");
        assert_eq!(l.check(100, 51), None, "area");
    }

    #[test]
    fn sizes_that_are_not_sizes_are_refused() {
        for (w, h) in [(0, 1), (1, 0), (-1, 1), (1, -1), (i64::MIN, i64::MAX)] {
            assert_eq!(FrameLimits::NONE.check(w, h), None, "{w}x{h}");
        }
    }

    /// `as u32` used to keep the low half of a size: 2^32 + 1 was 1.
    #[test]
    fn a_size_past_32_bits_is_refused_rather_than_truncated() {
        assert_eq!(FrameLimits::NONE.check((1 << 32) + 1, 1), None);
    }

    #[test]
    fn the_byte_count_does_not_overflow() {
        let side = i64::from(i32::MAX);
        // (2^31 - 1)^2 * 4 is under 2^64 but over isize::MAX.
        assert_eq!(FrameLimits::NONE.check(side, side), None);
        assert_eq!(limits(u32::MAX, u32::MAX).check(side, side), None);
    }

    #[test]
    fn the_defaults_take_8k_and_no_more() {
        let l = FrameLimits::untrusted(&UntrustedOptions::new());
        assert!(l.check(7680, 4320).is_some());
        assert!(l.check(4320, 7680).is_some());
        assert!(l.check(8192, 8192).is_none());
        assert!(l.check(8193, 1).is_none());
    }
}
