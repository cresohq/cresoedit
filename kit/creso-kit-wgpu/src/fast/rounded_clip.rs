// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! The private rounded-clip layer protocol is shared with the Metal renderer:
//! reserved sprite ids identify drawable groups, each carrying padding-edge geometry.
//! Every colour pipeline evaluates its stack of padding edges. A disabled
//! binding keeps ordinary frames on the same pipelines without mask passes.

use gpui::{AtlasTextureId, LayerFrame, Scene};
/// Three texels per padding edge: bounds, horizontal radii and vertical radii,
/// each four `f32` stored as their bits in a [`DATA_FORMAT`] texel. Texture
/// transport also works on WebGL without storage buffers.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Clip {
    bounds: [f32; 4],
    horizontal: [f32; 4],
    vertical: [f32; 4],
}

impl Clip {
    pub(crate) fn new(sprite: &gpui::PolychromeSprite, child: &Scene) -> Self {
        let b = sprite.bounds;
        let r = sprite.corner_radii;
        let v = child
            .layers
            .frames
            .iter()
            .find(|frame| frame.key.0 == u32::MAX)
            .expect("rounded clip geometry")
            .background;
        Self {
            bounds: [b.origin.x.0, b.origin.y.0, b.right().0, b.bottom().0],
            horizontal: [
                r.top_left.0,
                r.top_right.0,
                r.bottom_right.0,
                r.bottom_left.0,
            ],
            vertical: [v.r, v.g, v.b, v.a],
        }
    }
}

#[cfg(any(test, feature = "headless-renderer"))]
pub(crate) fn headless_instance() -> wgpu::Instance {
    if cfg!(target_os = "macos") {
        wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            flags: wgpu::InstanceFlags::default(),
            backend_options: wgpu::BackendOptions::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display: None,
        })
    } else {
        crate::WgpuContext::instance(None)
    }
}

/// The format of the clip data texture: the bits of four `f32` a texel, which
/// the shaders turn back with `bitcast`, not `Rgba32Float`.
///
/// The shaders read it with `textureLoad` and no sampler, so on GL the
/// texture's own filters decide whether it is complete. wgpu-hal's GL backend
/// resets them to nearest only for a format it reports as not filterable, and
/// it reports `Rgba32Float` as filterable whenever the driver has
/// `GL_EXT_color_buffer_float`, with or without `GL_OES_texture_float_linear`.
/// Without that extension a 32-bit float texture with GL's default linear
/// filters is incomplete and reads as (0, 0, 0, 1) (seen on Mali-G72, GLES):
/// every clip has no width, its coverage is 0, and nothing inside a rounded
/// clip is drawn. An integer texture gets nearest filters on every driver.
const DATA_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Uint;

#[derive(Clone)]
pub(crate) struct Bindings {
    pub(crate) layout: wgpu::BindGroupLayout,
    pub(crate) unmasked: wgpu::BindGroup,
}

impl Bindings {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rounded_clip_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(16),
                    },
                    count: None,
                },
            ],
        });
        let dummy = texture(device, DATA_FORMAT, 1, 1);
        let flags = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rounded_clip_flags"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM,
            mapped_at_creation: false,
        });
        let unmasked = bind(
            device,
            &layout,
            &dummy.create_view(&Default::default()),
            &flags,
        );
        Self { layout, unmasked }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ClipPass {
    Main,
    Tile,
}

#[derive(Default)]
pub(crate) struct ClipSets {
    clips: Vec<Clip>,
    ranges: Vec<[u32; 2]>,
}

impl ClipSets {
    pub(crate) fn push(&mut self, clips: &[Clip]) -> usize {
        let index = self.ranges.len();
        self.ranges
            .push([clips.len() as u32, self.clips.len() as u32]);
        self.clips.extend_from_slice(clips);
        index
    }
}

#[derive(Default)]
pub(crate) struct Masks {
    sets: ClipSets,
    main: Mask,
    tiles: Vec<Mask>,
    used_tiles: usize,
    staging: Staging,
}

const MAX_RETAINED_TILE_MASKS: usize = 16;

impl Masks {
    pub(crate) fn begin_frame(&mut self) {
        self.used_tiles = 0;
    }

    pub(crate) fn finish_frame(&mut self) {
        self.tiles.truncate(MAX_RETAINED_TILE_MASKS);
    }

    pub(crate) fn begin_pass(&mut self) -> &mut ClipSets {
        self.sets.clips.clear();
        self.sets.ranges.clear();
        &mut self.sets
    }

    pub(crate) fn bind<'a>(
        &'a mut self,
        target: &'a crate::fast::frame::FrameTarget<'_>,
        pass: ClipPass,
    ) -> (&'a wgpu::BindGroup, u32) {
        let bindings = &target.bind_group_layouts.fast_rounded_clip;
        if self.sets.ranges.is_empty() {
            return (&bindings.unmasked, 0);
        }
        let mask = match pass {
            ClipPass::Main => &mut self.main,
            ClipPass::Tile => {
                let index = self.used_tiles;
                self.used_tiles += 1;
                if index == self.tiles.len() {
                    self.tiles.push(Mask::default());
                }
                &mut self.tiles[index]
            }
        };
        mask.prepare(
            target.device,
            target.queue,
            &bindings.layout,
            &self.sets,
            &mut self.staging,
        )
    }
}

#[derive(Default)]
struct Staging {
    texture: Vec<u8>,
    flags: Vec<u32>,
}

#[derive(Default)]
struct Mask {
    resources: Option<MaskResources>,
    uploaded: ClipSets,
}

struct MaskResources {
    layout: wgpu::BindGroupLayout,
    texture: wgpu::Texture,
    flags: wgpu::Buffer,
    group: wgpu::BindGroup,
}

impl Mask {
    fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        sets: &ClipSets,
        staging: &mut Staging,
    ) -> (&wgpu::BindGroup, u32) {
        let limits = device.limits();
        let alignment = limits.min_uniform_buffer_offset_alignment.max(16);
        let texels = sets.clips.len() as u64 * 3;
        let flag_size = alignment as u64 * (sets.ranges.len() as u64 + 1);
        let held = self
            .resources
            .as_ref()
            .filter(|resources| resources.layout == *layout);
        let held_texture = held
            .map(|resources| &resources.texture)
            .filter(|texture| u64::from(texture.width()) * u64::from(texture.height()) >= texels);
        let held_flags = held
            .map(|resources| &resources.flags)
            .filter(|flags| flags.size() >= flag_size);
        let texture_grew = held_texture.is_none();
        let flags_grew = held_flags.is_none();
        if texture_grew || flags_grew {
            let mask = held_texture.cloned().unwrap_or_else(|| {
                let max_side = u64::from(limits.max_texture_dimension_2d);
                assert!(
                    texels <= max_side * max_side,
                    "rounded clip mask exceeds texture limits"
                );
                let width = texels.next_power_of_two().min(max_side);
                let height = texels.div_ceil(width).next_power_of_two().min(max_side);
                texture(device, DATA_FORMAT, width as u32, height as u32)
            });
            let flags = held_flags.cloned().unwrap_or_else(|| {
                assert!(
                    flag_size <= limits.max_buffer_size,
                    "rounded clip flags exceed buffer limits"
                );
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("rounded_clip_flags"),
                    size: flag_size.next_power_of_two().min(limits.max_buffer_size),
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            });
            let group = bind(
                device,
                layout,
                &mask.create_view(&Default::default()),
                &flags,
            );
            self.resources = Some(MaskResources {
                layout: layout.clone(),
                texture: mask,
                flags,
                group,
            });
        }

        let resources = self.resources.as_ref().unwrap();
        let data = bytemuck::cast_slice::<Clip, u8>(&sets.clips);
        if texture_grew || data != bytemuck::cast_slice::<Clip, u8>(&self.uploaded.clips) {
            let width = u64::from(resources.texture.width()).min(texels) as u32;
            let bytes_per_row = width * 16;
            let height = texels.div_ceil(u64::from(width)) as u32;
            staging.texture.clear();
            staging.texture.extend_from_slice(data);
            staging
                .texture
                .resize(bytes_per_row as usize * height as usize, 0);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &resources.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &staging.texture,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            self.uploaded.clips.clone_from(&sets.clips);
        }
        if flags_grew || sets.ranges != self.uploaded.ranges {
            staging.flags.clear();
            staging.flags.resize((flag_size / 4) as usize, 0);
            let stride = (alignment / 4) as usize;
            for (row, range) in staging
                .flags
                .chunks_exact_mut(stride)
                .skip(1)
                .zip(&sets.ranges)
            {
                row[..2].copy_from_slice(range);
            }
            queue.write_buffer(&resources.flags, 0, bytemuck::cast_slice(&staging.flags));
            self.uploaded.ranges.clone_from(&sets.ranges);
        }
        (&resources.group, alignment)
    }
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
    flags: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("rounded_clip_bind_group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: flags,
                    offset: 0,
                    size: wgpu::BufferSize::new(16),
                }),
            },
        ],
    })
}

pub(crate) fn texture(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("rounded_clip_mask"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

pub(crate) fn group(scene: &Scene, texture: AtlasTextureId) -> Option<&LayerFrame> {
    if texture.index < 0xF100_0000 {
        return None;
    }
    let key = texture.index - 0xF000_0000;
    scene
        .layers
        .frames
        .iter()
        .find(|frame| frame.key.0 == key && frame.tile_size == 0)
}

#[cfg(test)]
mod tests {
    use super::{Bindings, Clip, ClipSets, Staging};
    use super::{MAX_RETAINED_TILE_MASKS, Mask, Masks};
    use crate::fast::shader_source::full as shader;

    #[test]
    fn tile_masks_survive_idle_frames_up_to_the_retention_limit() {
        let mut masks = Masks::default();
        masks
            .tiles
            .resize_with(MAX_RETAINED_TILE_MASKS + 1, Mask::default);
        masks.begin_frame();
        masks.finish_frame();
        assert_eq!(masks.tiles.len(), MAX_RETAINED_TILE_MASKS);
    }

    #[test]
    fn rounded_clip_mask_reuses_unchanged_data() {
        let (context, _) = crate::WgpuContext::new_headless().expect("clip cache requires a GPU");
        let (device, queue) = (&context.device, &context.queue);
        let bindings = Bindings::new(device);
        let mut mask = Mask::default();
        let mut sets = ClipSets::default();
        sets.push(&[Clip {
            bounds: [0., 0., 20., 20.],
            horizontal: [3.; 4],
            vertical: [3.; 4],
        }]);
        let prepare = |mask: &mut Mask, sets: &ClipSets, staging: &mut Staging| {
            mask.prepare(device, queue, &bindings.layout, sets, staging)
                .0
                .clone()
        };
        let mut large = ClipSets::default();
        large.push(&[sets.clips[0]; 64]);
        let first = prepare(&mut mask, &large, &mut Staging::default());

        let mut staging = Staging::default();
        assert_eq!(prepare(&mut mask, &sets, &mut staging), first);
        assert_eq!(staging.texture.len(), size_of::<Clip>());
        staging.texture.clear();
        staging.flags.clear();
        assert_eq!(prepare(&mut mask, &sets, &mut staging), first);
        assert!(staging.texture.is_empty() && staging.flags.is_empty());
    }

    fn validate(source: &str, capabilities: naga::valid::Capabilities) {
        let module = naga::front::wgsl::parse_str(source).expect("rounded clip shader parses");
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), capabilities)
            .validate(&module)
            .expect("rounded clip shader validates");
    }

    #[test]
    fn rounded_clip_storage_and_texture_shaders_validate() {
        for transport in [
            include_str!("../shaders_storage.wgsl"),
            include_str!("../shaders_webgl.wgsl"),
        ] {
            let source = format!("{}\n{transport}", include_str!("../shaders.wgsl"));
            let extended = shader(&source);
            validate(&extended, naga::valid::Capabilities::empty());
            assert_eq!(
                source.contains("var<storage"),
                extended.contains("var<storage")
            );
        }
    }

    /// The clip data is an integer texture in the layout, the texture and the
    /// shader: its sample type must not follow the device's features as
    /// `Rgba32Float`'s does (see `DATA_FORMAT`).
    #[test]
    fn clip_data_is_an_integer_texture_whatever_the_device_features() {
        for features in [wgpu::Features::empty(), wgpu::Features::all()] {
            assert_eq!(
                super::DATA_FORMAT.sample_type(None, Some(features)),
                Some(wgpu::TextureSampleType::Uint)
            );
        }
        // What the bug was: the float format's sample type follows a feature.
        assert_ne!(
            wgpu::TextureFormat::Rgba32Float.sample_type(None, Some(wgpu::Features::empty())),
            wgpu::TextureFormat::Rgba32Float
                .sample_type(None, Some(wgpu::Features::FLOAT32_FILTERABLE))
        );
        assert_eq!(super::DATA_FORMAT.block_copy_size(None), Some(16));
        for transport in [
            include_str!("../shaders_storage.wgsl"),
            include_str!("../shaders_webgl.wgsl"),
        ] {
            let source = format!("{}\n{transport}", include_str!("../shaders.wgsl"));
            let extended = shader(&source);
            assert_eq!(
                extended
                    .matches("var fast_clip_texture: texture_2d<u32>;")
                    .count(),
                1
            );
            let loads = extended.matches("textureLoad(fast_clip_texture").count();
            assert!(loads > 0);
            assert_eq!(
                loads,
                extended
                    .matches("bitcast<vec4<f32>>(textureLoad(fast_clip_texture")
                    .count()
            );
            validate(&extended, naga::valid::Capabilities::empty());
        }
    }

    #[test]
    fn rounded_clip_dual_source_shader_validates() {
        let source = format!(
            "enable dual_source_blending;\n{}\n{}\n{}",
            include_str!("../shaders.wgsl"),
            include_str!("../shaders_storage.wgsl"),
            include_str!("../shaders_subpixel.wgsl")
        );
        validate(
            &shader(&source),
            naga::valid::Capabilities::DUAL_SOURCE_BLENDING,
        );
    }

    #[test]
    fn webgl_rounded_clip_shader_has_no_dynamic_vector_indexing() {
        let source = format!(
            "{}\n{}",
            include_str!("../shaders.wgsl"),
            include_str!("../shaders_webgl.wgsl")
        );
        let extended = shader(&source);
        let module = naga::front::wgsl::parse_str(&extended).expect("webgl shader parses");
        let info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("webgl shader validates");

        let mut dynamic_vector_accesses = Vec::new();
        for (handle, function) in module.functions.iter() {
            let fn_info = &info[handle];
            for (_, expr) in function.expressions.iter() {
                if let naga::Expression::Access { base, .. } = expr {
                    let is_vector = matches!(
                        fn_info[*base].ty.inner_with(&module.types),
                        naga::TypeInner::Vector { .. }
                    );
                    if is_vector {
                        dynamic_vector_accesses.push(function.name.clone().unwrap_or_default());
                    }
                }
            }
        }
        assert!(
            dynamic_vector_accesses.is_empty(),
            "dynamic vector indexing in functions: {dynamic_vector_accesses:?}"
        );
    }
}
