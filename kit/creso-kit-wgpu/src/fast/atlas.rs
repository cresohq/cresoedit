// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! Tiles bigger than the atlas can ever hold.
//!
//! Upstream's `WgpuAtlasTextures::allocate` makes a new texture when no existing
//! one has room for a tile, sized to the tile but clamped to the device's
//! `max_texture_dimension_2d`. For a tile wider or taller than that limit the
//! new texture can't hold it either: its allocation fails, the empty texture
//! stays in the atlas, nothing is cached, and the next frame that paints the
//! same image makes another one. An image of 32768 × 16384 thus adds a 16384²
//! RGBA texture (1 GiB) on every frame until the process runs out of memory.
//! `allocate` asks [`fits`] first and fails without making a texture.

use gpui::{AtlasTextureKind, DevicePixels, Size};

/// Maximum 2D texture dimension supported by `device`, used to keep the atlas
/// allocation cap in sync when a window recovers on a different device or
/// backend.
pub(crate) fn max_texture_size(device: &wgpu::Device) -> u32 {
    device.limits().max_texture_dimension_2d
}

/// Whether a tile of `size` can fit in a texture no bigger than
/// `max_texture_size` on each side.
pub(crate) fn fits(size: Size<DevicePixels>, max_texture_size: u32) -> bool {
    let max = i64::from(max_texture_size);
    i64::from(size.width.0) <= max && i64::from(size.height.0) <= max
}

/// Checks that `bytes` holds the pixels of a tile of `size`. The device rejects others, and with
/// them the frame.
pub(crate) fn check_length(
    size: Size<DevicePixels>,
    kind: AtlasTextureKind,
    bytes: &[u8],
) -> anyhow::Result<()> {
    let pixel = match kind {
        AtlasTextureKind::Monochrome => 1,
        AtlasTextureKind::Subpixel | AtlasTextureKind::Polychrome => 4,
    };
    let length = i64::from(size.width.0) * i64::from(size.height.0) * pixel;
    anyhow::ensure!(
        i64::try_from(bytes.len()) == Ok(length),
        "an image of {} x {} pixels has {} bytes instead of {length}",
        size.width.0,
        size.height.0,
        bytes.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{check_length, fits};
    use gpui::{AtlasTextureKind, DevicePixels, Size};

    fn tile(width: i32, height: i32) -> Size<DevicePixels> {
        gpui::size(DevicePixels(width), DevicePixels(height))
    }

    #[test]
    fn a_tile_over_the_limit_on_either_side_never_fits() {
        assert!(!fits(tile(32768, 16384), 16384));
        assert!(!fits(tile(16385, 1), 16384));
        assert!(!fits(tile(1, 8193), 8192));
    }

    #[test]
    fn a_tile_needs_all_its_pixels() {
        let (mono, color) = (AtlasTextureKind::Monochrome, AtlasTextureKind::Polychrome);
        for (kind, length, fits) in [
            (mono, 6, true),
            (mono, 5, false),
            (color, 24, true),
            (color, 6, false),
            (color, 25, false),
        ] {
            let checked = check_length(tile(2, 3), kind, &vec![0; length]);
            assert_eq!(checked.is_ok(), fits, "{kind:?} {length}");
        }
    }

    #[test]
    fn a_tile_up_to_the_limit_fits() {
        assert!(fits(tile(16384, 16384), 16384));
        assert!(fits(tile(1920, 1080), 8192));
        assert!(fits(tile(1, 1), 2048));
    }
}
