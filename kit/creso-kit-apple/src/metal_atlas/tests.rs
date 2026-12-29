use super::*;
use gpui::{PlatformAtlas, point, size};
use objc2_metal::{MTLCreateSystemDefaultDevice, MTLGPUFamily};
use std::borrow::Cow;

#[test]
fn test_remove_clears_stale_keys_from_tiles_by_key() {
    let atlas = create_atlas();

    let small = Size {
        width: DevicePixels(64),
        height: DevicePixels(64),
    };

    let key_a = make_image_key(1, 0);
    let key_b = make_image_key(2, 0);
    let key_c = make_image_key(3, 0);

    let tile_a = insert_tile(&atlas, key_a.clone(), small);
    let tile_b = insert_tile(&atlas, key_b.clone(), small);
    let tile_c = insert_tile(&atlas, key_c.clone(), small);

    assert_eq!(tile_a.texture_id, tile_b.texture_id);
    assert_eq!(tile_b.texture_id, tile_c.texture_id);

    // Remove A: texture still has B and C, so it stays.
    // The key for A must be removed from tiles_by_key.
    atlas.remove(&key_a);

    // Remove B: texture still has C.
    atlas.remove(&key_b);

    // Remove C: texture becomes unreferenced and is deleted.
    atlas.remove(&key_c);

    // Re-inserting A must allocate a fresh tile on a new texture,
    // NOT return a stale tile referencing the deleted texture.
    let tile_a2 = insert_tile(&atlas, key_a, small);
    assert_eq!(tile_a2.texture_id, tile_a.texture_id);

    // The texture must actually exist — this would panic before the fix.
    assert!(atlas.metal_texture(tile_a2.texture_id).is_some());
}

#[test]
fn test_metal_texture_is_none_after_last_tile_removed() {
    let atlas = create_atlas();

    let key = make_image_key(1, 0);
    let tile = insert_tile(
        &atlas,
        key.clone(),
        Size {
            width: DevicePixels(64),
            height: DevicePixels(64),
        },
    );
    assert!(atlas.metal_texture(tile.texture_id).is_some());

    // A scene built before the removal may still carry `tile`; looking its
    // texture up must report the gap instead of panicking.
    atlas.remove(&key);
    assert!(atlas.metal_texture(tile.texture_id).is_none());
}

#[test]
fn test_invalid_upload_does_not_allocate() {
    let atlas = create_atlas();
    let mut state = atlas.state.lock();
    for (kind, short_bytes, short_error) in [
        (
            AtlasTextureKind::Monochrome,
            &[][..],
            "atlas upload byte length is 0, expected at least 1",
        ),
        (
            AtlasTextureKind::Polychrome,
            &[0][..],
            "atlas upload byte length is 1, expected at least 4",
        ),
    ] {
        for (width, height, bytes, expected_error) in [
            (1, 1, short_bytes, short_error),
            (0, 1, &[][..], "atlas dimensions must be positive"),
            (1, 0, &[][..], "atlas dimensions must be positive"),
            (i32::MIN, 1, &[][..], "atlas dimensions must be positive"),
            (1, i32::MIN, &[][..], "atlas dimensions must be positive"),
        ] {
            assert_eq!(
                state
                    .backend
                    .insert(
                        kind,
                        true,
                        size(DevicePixels(width), DevicePixels(height)),
                        bytes,
                    )
                    .err()
                    .map(|error| error.to_string()),
                Some(expected_error.to_owned())
            );
            for textures in [
                &state.backend.monochrome_textures,
                &state.backend.polychrome_textures,
            ] {
                assert_eq!((textures.textures.len(), textures.free_list.len()), (0, 0));
            }
        }
    }
}

#[test]
fn test_texture_upload_preserves_pixel_layout() -> Result<()> {
    let atlas = create_atlas();
    let mut state = atlas.state.lock();
    for (kind, bytes_per_pixel) in [
        (AtlasTextureKind::Monochrome, 1),
        (AtlasTextureKind::Polychrome, 4),
    ] {
        let texture = state.backend.push_texture(
            size(DevicePixels(8), DevicePixels(8)),
            kind,
            false,
            true,
        )?;
        texture.upload(
            Point::default(),
            &AtlasUpload::new(
                kind,
                size(DevicePixels(8), DevicePixels(8)),
                &vec![0; 8 * 8 * bytes_per_pixel],
            )?,
        )?;
        let pixels = (1..=3 * 2 * bytes_per_pixel)
            .map(|value| value as u8)
            .collect::<Vec<_>>();
        texture.upload(
            point(DevicePixels(2), DevicePixels(3)),
            &AtlasUpload::new(kind, size(DevicePixels(3), DevicePixels(2)), &pixels)?,
        )?;
        let mut actual = vec![0; 8 * 8 * bytes_per_pixel];
        unsafe {
            texture
                .metal_texture
                .getBytes_bytesPerRow_fromRegion_mipmapLevel(
                    NonNull::from(actual.as_mut_slice()).cast(),
                    8 * bytes_per_pixel,
                    MTLRegion {
                        origin: MTLOrigin { x: 0, y: 0, z: 0 },
                        size: MTLSize {
                            width: 8,
                            height: 8,
                            depth: 1,
                        },
                    },
                    0,
                );
        }
        let mut expected = vec![0; actual.len()];
        for row in 0..2 {
            let start = ((row + 3) * 8 + 2) * bytes_per_pixel;
            let source = row * 3 * bytes_per_pixel;
            expected[start..start + 3 * bytes_per_pixel]
                .copy_from_slice(&pixels[source..source + 3 * bytes_per_pixel]);
        }
        assert_eq!(actual, expected);
    }
    Ok(())
}

#[test]
fn test_oversized_tiles_use_dedicated_exact_size_textures() {
    let atlas = create_atlas();

    let wide = size(DevicePixels(1400), DevicePixels(300));
    let small = size(DevicePixels(32), DevicePixels(32));

    let wide_key = make_image_key(1, 0);
    let small_key = make_image_key(2, 0);

    let wide_tile = insert_tile(&atlas, wide_key.clone(), wide);
    let small_tile = insert_tile(&atlas, small_key, small);

    assert_ne!(wide_tile.texture_id, small_tile.texture_id);
    let wide_texture = atlas
        .metal_texture(wide_tile.texture_id)
        .expect("wide texture should exist");
    assert_eq!(wide_texture.width(), 1400);
    assert_eq!(wide_texture.height(), 300);
    assert_eq!(
        atlas.texture_bytes(wide_tile.texture_id),
        wide_texture.allocatedSize().max(1400 * 300 * 4)
    );

    atlas.remove(&wide_key);
    assert!(atlas.metal_texture(wide_tile.texture_id).is_none());
    assert!(atlas.metal_texture(small_tile.texture_id).is_some());
}

#[test]
fn test_in_flight_packed_tile_deallocation_waits_for_frame_completion() {
    let atlas = create_shared_atlas();

    let small = size(DevicePixels(64), DevicePixels(64));
    let medium = size(DevicePixels(500), DevicePixels(500));

    let keeper_tile = insert_tile(&atlas, make_image_key(1, 0), small);
    let key_a = make_image_key(2, 0);
    let tile_a = insert_tile(&atlas, key_a.clone(), medium);
    let tile_b = insert_tile(&atlas, make_image_key(3, 0), medium);
    assert_eq!(keeper_tile.texture_id, tile_a.texture_id);
    assert_eq!(keeper_tile.texture_id, tile_b.texture_id);

    let frame_guard = atlas.begin_frame();
    atlas.remove(&key_a);

    let key_in_flight = make_image_key(4, 0);
    let tile_while_in_flight = insert_tile(&atlas, key_in_flight.clone(), medium);
    assert_ne!(tile_while_in_flight.texture_id, keeper_tile.texture_id);
    atlas.remove(&key_in_flight);

    drop(frame_guard);

    let tile_after_complete = insert_tile(&atlas, make_image_key(5, 0), medium);
    assert_eq!(tile_after_complete.texture_id, keeper_tile.texture_id);
}

#[test]
fn test_cancelled_frame_does_not_retire_earlier_in_flight_frame() {
    let atlas = create_shared_atlas();

    let small = size(DevicePixels(64), DevicePixels(64));
    let medium = size(DevicePixels(500), DevicePixels(500));

    let keeper_tile = insert_tile(&atlas, make_image_key(1, 0), small);
    let key_a = make_image_key(2, 0);
    let tile_a = insert_tile(&atlas, key_a.clone(), medium);
    let tile_b = insert_tile(&atlas, make_image_key(3, 0), medium);
    assert_eq!(keeper_tile.texture_id, tile_a.texture_id);
    assert_eq!(keeper_tile.texture_id, tile_b.texture_id);

    let frame_one = atlas.begin_frame();
    atlas.remove(&key_a);
    let frame_two = atlas.begin_frame();
    drop(frame_two);

    let key_while_frame_one_active = make_image_key(4, 0);
    let tile_while_active = insert_tile(&atlas, key_while_frame_one_active.clone(), medium);
    assert_ne!(tile_while_active.texture_id, keeper_tile.texture_id);
    atlas.remove(&key_while_frame_one_active);

    drop(frame_one);

    let tile_after_frame_one = insert_tile(&atlas, make_image_key(5, 0), medium);
    assert_eq!(tile_after_frame_one.texture_id, keeper_tile.texture_id);
}

#[test]
fn test_transient_and_small_keeper_cycles_do_not_fragment_pages() {
    let atlas = create_atlas();

    for (base_id, transient_side) in [(0usize, 1000i32), (100usize, 500i32)] {
        let transient_size = size(DevicePixels(transient_side), DevicePixels(transient_side));
        let keeper_size = size(DevicePixels(8), DevicePixels(8));
        for step in 0..17 {
            let transient_key = make_image_key(base_id + step * 2, 0);
            let keeper_key = make_image_key(base_id + step * 2 + 1, 0);
            insert_tile(&atlas, transient_key.clone(), transient_size);
            insert_tile(&atlas, keeper_key, keeper_size);
            atlas.remove(&transient_key);
        }
    }

    let live_polychrome_textures = atlas
        .state
        .lock()
        .backend
        .polychrome_textures
        .textures
        .iter()
        .filter(|slot| slot.is_some())
        .count();
    assert_eq!(live_polychrome_textures, 1);
}

fn create_atlas() -> MetalAtlas {
    let device = MTLCreateSystemDefaultDevice().expect("no Metal device available");
    let supports_shared_storage = device.supportsFamily(MTLGPUFamily::Apple1);
    MetalAtlas::new(device, supports_shared_storage)
}

/// An atlas behind an `Arc`, as [`MetalAtlas::begin_frame`] requires.
#[expect(
    clippy::arc_with_non_send_sync,
    reason = "MetalAtlas::begin_frame requires Arc, not Send or Sync"
)]
fn create_shared_atlas() -> Arc<MetalAtlas> {
    Arc::new(create_atlas())
}

fn make_image_key(image_id: usize, frame_index: usize) -> AtlasKey {
    AtlasKey::Image(gpui::RenderImageParams {
        image_id: gpui::ImageId(image_id),
        frame_index,
    })
}

fn insert_tile(atlas: &MetalAtlas, key: AtlasKey, size: Size<DevicePixels>) -> AtlasTile {
    atlas
        .get_or_insert_with(key, &mut || {
            let byte_count = (size.width.0 as usize) * (size.height.0 as usize) * 4;
            Ok(Some((size, Cow::Owned(vec![0u8; byte_count]))))
        })
        .expect("inserting atlas tile")
        .expect("retrieving inserted atlas tile")
}
