use super::*;
use gpui::block_on;
use gpui::{ImageId, RenderImageParams};
use std::sync::Arc;

fn test_device_and_queue() -> anyhow::Result<(Arc<wgpu::Device>, Arc<wgpu::Queue>)> {
    block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            flags: wgpu::InstanceFlags::default(),
            backend_options: wgpu::BackendOptions::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display: None,
        });
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|error| anyhow::anyhow!("failed to request adapter: {error}"))?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("wgpu_atlas_test_device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits())
                    .using_alignment(adapter.limits()),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                default_queue: wgpu::QueueDescriptor::default(),
            })
            .await
            .map_err(|error| anyhow::anyhow!("failed to request device: {error}"))?;
        Ok((Arc::new(device), Arc::new(queue)))
    })
}

#[test]
fn before_frame_skips_uploads_for_removed_texture() -> anyhow::Result<()> {
    let (device, queue) = test_device_and_queue()?;

    let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);
    let key = AtlasKey::Image(RenderImageParams {
        image_id: ImageId(1),
        frame_index: 0,
    });
    let size = Size {
        width: DevicePixels(1),
        height: DevicePixels(1),
    };
    let mut build = || Ok(Some((size, Cow::Owned(vec![0, 0, 0, 255]))));

    // Regression test: before the fix, this panicked in flush_uploads
    atlas
        .get_or_insert_with(key.clone(), &mut build)?
        .expect("tile should be created");
    atlas.remove(&key);
    atlas.before_frame();
    Ok(())
}

#[test]
fn reused_texture_id_has_new_generation() -> anyhow::Result<()> {
    let (device, queue) = test_device_and_queue()?;
    let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);
    let size = Size {
        width: DevicePixels(700),
        height: DevicePixels(700),
    };
    let make_key = |image_id| {
        AtlasKey::Image(RenderImageParams {
            image_id: ImageId(image_id),
            frame_index: 0,
        })
    };
    let insert = |key: AtlasKey| {
        atlas
            .get_or_insert_with(key, &mut || {
                Ok(Some((
                    size,
                    Cow::Owned(vec![0; size.width.0 as usize * size.height.0 as usize * 4]),
                )))
            })
            .expect("allocation should succeed")
            .expect("callback returns Some")
    };

    let first_key = make_key(1);
    let first_tile = insert(first_key.clone());
    let first_generation = atlas
        .get_texture_info(first_tile.texture_id)
        .context("first texture should exist")?
        .generation;
    atlas.remove(&first_key);
    assert!(atlas.get_texture_info(first_tile.texture_id).is_none());

    let second_tile = insert(make_key(2));
    let second_generation = atlas
        .get_texture_info(second_tile.texture_id)
        .context("second texture should exist")?
        .generation;

    assert_eq!(second_tile.texture_id, first_tile.texture_id);
    assert_ne!(second_generation, first_generation);
    Ok(())
}

#[test]
fn swizzle_upload_data_preserves_bgra_uploads() {
    let input = vec![0x10, 0x20, 0x30, 0x40];
    assert_eq!(
        swizzle_upload_data(&input, wgpu::TextureFormat::Bgra8Unorm).as_ref(),
        input.as_slice()
    );
}

#[test]
fn swizzle_upload_data_converts_bgra_to_rgba() {
    let input = vec![0x10, 0x20, 0x30, 0x40, 0xAA, 0xBB, 0xCC, 0xDD];
    assert_eq!(
        swizzle_upload_data(&input, wgpu::TextureFormat::Rgba8Unorm).as_ref(),
        &[0x30, 0x20, 0x10, 0x40, 0xCC, 0xBB, 0xAA, 0xDD]
    );
}

#[test]
fn oversized_tiles_use_dedicated_exact_size_textures() -> anyhow::Result<()> {
    let (device, queue) = test_device_and_queue()?;
    let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);

    let wide = Size {
        width: DevicePixels(1400),
        height: DevicePixels(300),
    };
    let small = Size {
        width: DevicePixels(32),
        height: DevicePixels(32),
    };

    let wide_key = AtlasKey::Image(RenderImageParams {
        image_id: ImageId(1),
        frame_index: 0,
    });
    let small_key = AtlasKey::Image(RenderImageParams {
        image_id: ImageId(2),
        frame_index: 0,
    });

    let wide_tile = atlas
        .get_or_insert_with(wide_key.clone(), &mut || {
            Ok(Some((wide, Cow::Owned(vec![0u8; 1400 * 300 * 4]))))
        })?
        .context("wide tile should be allocated")?;
    let small_tile = atlas
        .get_or_insert_with(small_key, &mut || {
            Ok(Some((small, Cow::Owned(vec![0u8; 32 * 32 * 4]))))
        })?
        .context("small tile should be allocated")?;

    assert_ne!(wide_tile.texture_id, small_tile.texture_id);
    {
        let lock = atlas.state.lock();
        let wide_texture = lock
            .backend
            .storage
            .get(wide_tile.texture_id)
            .context("wide texture should exist")?;
        assert_eq!(wide_texture.texture.width(), 1400);
        assert_eq!(wide_texture.texture.height(), 300);
    }

    assert!(!atlas.take_dropped_textures());
    atlas.remove(&wide_key);
    assert!(atlas.get_texture_info(wide_tile.texture_id).is_none());
    assert!(atlas.get_texture_info(small_tile.texture_id).is_some());
    assert!(atlas.take_dropped_textures());
    assert!(!atlas.take_dropped_textures());
    Ok(())
}

#[test]
fn transient_and_small_keeper_cycles_do_not_fragment_pages() -> anyhow::Result<()> {
    let (device, queue) = test_device_and_queue()?;
    let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);

    let make_key = |image_id: usize| {
        AtlasKey::Image(RenderImageParams {
            image_id: ImageId(image_id),
            frame_index: 0,
        })
    };
    let insert = |key: AtlasKey, size: Size<DevicePixels>| {
        let byte_count = (size.width.0 as usize) * (size.height.0 as usize) * 4;
        atlas
            .get_or_insert_with(key, &mut || {
                Ok(Some((size, Cow::Owned(vec![0u8; byte_count]))))
            })
            .expect("allocation should succeed")
            .expect("callback returns Some")
    };

    for (base_id, transient_side) in [(0usize, 1000i32), (100usize, 500i32)] {
        let transient_size = Size {
            width: DevicePixels(transient_side),
            height: DevicePixels(transient_side),
        };
        let keeper_size = Size {
            width: DevicePixels(8),
            height: DevicePixels(8),
        };
        for step in 0..17 {
            let transient_key = make_key(base_id + step * 2);
            let keeper_key = make_key(base_id + step * 2 + 1);
            insert(transient_key.clone(), transient_size);
            insert(keeper_key, keeper_size);
            atlas.remove(&transient_key);
        }
    }

    let live_polychrome_textures = atlas
        .state
        .lock()
        .backend
        .storage
        .polychrome_textures
        .textures
        .iter()
        .filter(|slot| slot.is_some())
        .count();
    assert_eq!(live_polychrome_textures, 1);
    Ok(())
}

#[test]
fn remove_cancels_pending_upload_on_shared_packed_texture() -> anyhow::Result<()> {
    let (device, queue) = test_device_and_queue()?;
    let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);

    let keeper_key = AtlasKey::Image(RenderImageParams {
        image_id: ImageId(1),
        frame_index: 0,
    });
    let transient_key = AtlasKey::Image(RenderImageParams {
        image_id: ImageId(2),
        frame_index: 0,
    });
    let small = Size {
        width: DevicePixels(32),
        height: DevicePixels(32),
    };

    let keeper_tile = atlas
        .get_or_insert_with(keeper_key, &mut || {
            Ok(Some((small, Cow::Owned(vec![0u8; 32 * 32 * 4]))))
        })?
        .context("keeper tile should be allocated")?;
    let transient_tile = atlas
        .get_or_insert_with(transient_key.clone(), &mut || {
            Ok(Some((small, Cow::Owned(vec![1u8; 32 * 32 * 4]))))
        })?
        .context("transient tile should be allocated")?;
    assert_eq!(keeper_tile.texture_id, transient_tile.texture_id);

    assert_eq!(atlas.freed(), 0, "new tiles take no other tile's place");
    atlas.remove(&transient_key);
    assert_eq!(atlas.freed(), 1);
    let pending_uploads = &atlas.state.lock().backend.pending_uploads;
    assert_eq!(pending_uploads.len(), 1);
    assert!(pending_uploads.contains_key(&(keeper_tile.texture_id, keeper_tile.tile_id.0)));
    Ok(())
}

#[test]
fn clear_reports_glyphs_invalidated_once() -> anyhow::Result<()> {
    let (device, queue) = test_device_and_queue()?;
    let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);

    assert!(!atlas.take_glyphs_invalidated());
    atlas.clear();
    assert!(atlas.take_glyphs_invalidated());
    assert!(!atlas.take_glyphs_invalidated());
    Ok(())
}
