//! Picture sizes: what the decoder outputs for a given source.

/// Width and height of a picture in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FrameSize {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl FrameSize {
    /// Bytes of one BGRA frame of this size.
    pub fn bgra_len(self) -> usize {
        let bytes = u64::from(self.width) * u64::from(self.height) * 4;
        usize::try_from(bytes).unwrap_or(usize::MAX)
    }
}

/// Scales `source` down to fit inside `max`, keeping its aspect ratio; never scales up.
///
/// Both sides come out even (most pixel formats need that) and at least 2 pixels.
pub fn fit_within(source: FrameSize, max: FrameSize) -> FrameSize {
    let (width, height) = (
        u64::from(source.width.max(1)),
        u64::from(source.height.max(1)),
    );
    let (max_w, max_h) = (u64::from(max.width.max(2)), u64::from(max.height.max(2)));
    // Scale factor = min(max_w / width, max_h / height, 1), kept in integers.
    let (out_w, out_h) = if width <= max_w && height <= max_h {
        (width, height)
    } else if width * max_h >= height * max_w {
        (max_w, (height * max_w / width).max(1))
    } else {
        ((width * max_h / height).max(1), max_h)
    };
    FrameSize {
        width: even(out_w),
        height: even(out_h),
    }
}

/// Rounds down to an even number of at least 2.
fn even(value: u64) -> u32 {
    let value = u32::try_from(value).unwrap_or(u32::MAX);
    (value & !1).max(2)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{FrameSize, fit_within};

    const HD: FrameSize = FrameSize {
        width: 1920,
        height: 1080,
    };

    const fn size(width: u32, height: u32) -> FrameSize {
        FrameSize { width, height }
    }

    #[test]
    fn keeps_small_pictures_and_scales_large_ones() {
        assert_eq!(fit_within(size(640, 360), HD), size(640, 360));
        assert_eq!(fit_within(size(3840, 2160), HD), size(1920, 1080));
        assert_eq!(fit_within(size(1080, 1920), HD), size(606, 1080));
        assert_eq!(fit_within(size(641, 361), HD), size(640, 360));
        assert_eq!(fit_within(size(0, 0), HD), size(2, 2));
        assert_eq!(size(4, 2).bgra_len(), 32);
    }

    proptest! {
        #[test]
        fn output_fits_and_is_even(w in 1u32..10_000, h in 1u32..10_000) {
            let out = fit_within(size(w, h), HD);
            prop_assert!(out.width <= w.max(2) && out.height <= h.max(2));
            prop_assert!(out.width <= HD.width && out.height <= HD.height);
            prop_assert_eq!(out.width % 2, 0);
            prop_assert_eq!(out.height % 2, 0);
            prop_assert!(out.width >= 2 && out.height >= 2);
        }
    }
}
