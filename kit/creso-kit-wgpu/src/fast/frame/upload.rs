// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! One upload for all of a frame's instance data.

use anyhow::{Context as _, Result};
use gpui::{PathCurve, PathPaint, PathTile};

use super::{FrameHost, InstanceSource, PlannedScene};
use crate::fast::bind_groups::BindGroupCache;

/// Where one scene's primitives landed in the instance buffer.
pub(crate) struct SceneUpload {
    pub(super) quads: InstanceBinding,
    pub(super) shadows: InstanceBinding,
    pub(super) underlines: InstanceBinding,
    pub(super) monochrome_sprites: InstanceBinding,
    pub(super) subpixel_sprites: InstanceBinding,
    pub(super) polychrome_sprites: InstanceBinding,
}

pub(super) struct InstanceBinding {
    pub(super) group: wgpu::BindGroup,
    pub(super) first: u32,
}

/// Where the frame's path tiles, curves and paints, those of every scene it
/// draws, landed in the instance buffer.
pub(crate) struct PathUpload {
    pub(super) group: Option<wgpu::BindGroup>,
    pub(super) tiles_first: u32,
    pub(super) paint_base: u32,
    pub(super) curve_base: u32,
}

/// Writes every scene's instance data, and the frame's paths. Storage arrays
/// share one staging buffer; WebGL arrays start on both a texel boundary and
/// a whole record, so its shaders can index them absolutely through the
/// instance texture.
pub(super) fn upload(
    host: &mut impl FrameHost,
    bind_groups: &BindGroupCache,
    scenes: &[PlannedScene],
    paints: &[PathPaint],
    curves: &[PathCurve],
    tiles: &[PathTile],
) -> Result<(Vec<SceneUpload>, PathUpload)> {
    const SCENE_ARRAYS: usize = 6;
    let mut arrays: Vec<&[u8]> = Vec::with_capacity(scenes.len() * SCENE_ARRAYS + 3);
    // SAFETY: the primitives and path records are `#[repr(C)]` plain data, as
    // upstream's `write_instance_binding` relies on too.
    unsafe {
        for planned in scenes {
            let scene = planned.scene;
            arrays.extend([
                bytes_of(&scene.quads),
                bytes_of(&scene.shadows),
                bytes_of(&scene.underlines),
                bytes_of(&scene.monochrome_sprites),
                bytes_of(&scene.subpixel_sprites),
                bytes_of(&scene.polychrome_sprites),
            ]);
        }
        arrays.extend([bytes_of(paints), bytes_of(curves), bytes_of(tiles)]);
    }

    let alignment = host.instance_data_alignment();
    let texture_transport = matches!(host.target()?.instance_data, InstanceSource::Texture(_));
    let mut strides = [
        size_of::<gpui::Quad>(),
        size_of::<gpui::Shadow>(),
        size_of::<gpui::Underline>(),
        size_of::<gpui::MonochromeSprite>(),
        size_of::<gpui::SubpixelSprite>(),
        size_of::<gpui::PolychromeSprite>(),
    ]
    .repeat(scenes.len());
    strides.extend([
        size_of::<PathPaint>(),
        size_of::<PathCurve>(),
        size_of::<PathTile>(),
    ]);
    let mut offsets = Vec::with_capacity(arrays.len());
    let mut end = 0u64;
    for (data, &stride) in arrays.iter().zip(&strides) {
        let alignment = if texture_transport {
            common_multiple(alignment, stride as u64)
        } else {
            alignment
        };
        let offset = end.next_multiple_of(alignment);
        offsets.push(offset);
        // wgpu rejects zero-sized bindings, so empty arrays still reserve the
        // 16-byte minimum.
        end = offset + binding_size(data);
        if texture_transport {
            end = end.next_multiple_of(16);
        }
    }
    let end = end.next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
    host.reserve_instance_data(end)?;

    let target = host.target()?;
    if let InstanceSource::Storage(buffer) = target.instance_data
        && arrays.iter().any(|data| !data.is_empty())
    {
        let size = wgpu::BufferSize::new(end).context("empty instance upload")?;
        let mut view = target
            .queue
            .write_buffer_with(buffer, 0, size)
            .context("instance upload rejected")?;
        for (&offset, data) in offsets.iter().zip(&arrays) {
            if !data.is_empty() {
                let offset = offset as usize;
                view.slice(offset..offset + data.len())
                    .copy_from_slice(data);
            }
        }
    }

    let texture_binding = if let InstanceSource::Texture(view) = target.instance_data {
        for (&offset, data) in offsets.iter().zip(&arrays) {
            if !data.is_empty() {
                host.write_instance_texture(offset, data);
            }
        }
        Some(target.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame_instance_texture"),
            layout: &target.bind_group_layouts.instances,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            }],
        }))
    } else {
        None
    };
    let first = |index: usize| match texture_transport {
        true => (offsets[index] / strides[index] as u64) as u32,
        false => 0,
    };

    let bind = |index: usize, label: &str| {
        if let Some(group) = &texture_binding {
            return InstanceBinding {
                group: group.clone(),
                first: first(index),
            };
        }
        let InstanceSource::Storage(buffer) = target.instance_data else {
            unreachable!()
        };
        InstanceBinding {
            group: bind_groups.storage(
                target.device,
                &target.bind_group_layouts.instances,
                label,
                buffer,
                offsets[index],
                binding_size(arrays[index]),
            ),
            first: 0,
        }
    };
    let uploads = (0..scenes.len())
        .map(|scene| {
            let first = scene * SCENE_ARRAYS;
            SceneUpload {
                quads: bind(first, "quads_bind_group"),
                shadows: bind(first + 1, "shadows_bind_group"),
                underlines: bind(first + 2, "underlines_bind_group"),
                monochrome_sprites: bind(first + 3, "monochrome_sprites_bind_group"),
                subpixel_sprites: bind(first + 4, "subpixel_sprites_bind_group"),
                polychrome_sprites: bind(first + 5, "polychrome_sprites_bind_group"),
            }
        })
        .collect();

    let (paint_index, curve_index, tile_index) = {
        let base = scenes.len() * SCENE_ARRAYS;
        (base, base + 1, base + 2)
    };
    let path_group = (!tiles.is_empty()).then(|| {
        let layout = &target.bind_group_layouts.path_tiles;
        match target.instance_data {
            InstanceSource::Texture(view) => {
                target.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("path_tiles_bind_group"),
                    layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(view),
                    }],
                })
            }
            InstanceSource::Storage(buffer) => {
                let entry = |binding: u32, index: usize| wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer,
                        offset: offsets[index],
                        size: wgpu::BufferSize::new(binding_size(arrays[index])),
                    }),
                };
                target.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("path_tiles_bind_group"),
                    layout,
                    entries: &[
                        entry(0, tile_index),
                        entry(1, curve_index),
                        entry(2, paint_index),
                    ],
                })
            }
        }
    });
    let paths = PathUpload {
        group: path_group,
        tiles_first: first(tile_index),
        paint_base: first(paint_index),
        curve_base: first(curve_index),
    };
    Ok((uploads, paths))
}

fn binding_size(data: &[u8]) -> u64 {
    (data.len() as u64).max(16)
}

fn common_multiple(left: u64, right: u64) -> u64 {
    let (mut a, mut b) = (left, right);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    left / a * right
}

pub(crate) unsafe fn bytes_of<T>(instances: &[T]) -> &[u8] {
    unsafe {
        std::slice::from_raw_parts(
            instances.as_ptr() as *const u8,
            std::mem::size_of_val(instances),
        )
    }
}
