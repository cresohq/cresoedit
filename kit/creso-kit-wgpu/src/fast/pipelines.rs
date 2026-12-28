// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! The renderer's shader modules, bind group layouts and render pipelines.

use std::num::NonZeroU64;

use crate::wgpu_renderer::{DEPTH_FORMAT, GammaParams, GlobalParams, WgpuRendererCore};

/// Shader variant for backends with storage buffer support.
const STORAGE_BUFFER_SHADERS: &str = concat!(
    include_str!("../shaders.wgsl"),
    include_str!("../shaders_storage.wgsl"),
);

/// Shader variant for adapters without storage buffers (some OpenGL ES drivers).
const WEBGL_SHADERS: &str = concat!(
    include_str!("../shaders.wgsl"),
    include_str!("../shaders_webgl.wgsl"),
);

/// Subpixel text rendering requires dual-source blending, so it gets its own variants.
const SUBPIXEL_STORAGE_BUFFER_SHADERS: &str = concat!(
    "enable dual_source_blending;\n",
    include_str!("../shaders.wgsl"),
    include_str!("../shaders_storage.wgsl"),
    include_str!("../shaders_subpixel.wgsl"),
);

const SUBPIXEL_WEBGL_SHADERS: &str = concat!(
    "enable dual_source_blending;\n",
    include_str!("../shaders.wgsl"),
    include_str!("../shaders_webgl.wgsl"),
    include_str!("../shaders_subpixel.wgsl"),
);

/// The shader modules pipelines are built from (`fast::pipeline_cache`).
pub(crate) struct WgpuShaderModules {
    main: wgpu::ShaderModule,
    subpixel: Option<wgpu::ShaderModule>,
}

pub(crate) struct WgpuPipelines {
    pub(crate) quads: wgpu::RenderPipeline,
    pub(crate) opaque_quads: wgpu::RenderPipeline,
    pub(crate) shadows: wgpu::RenderPipeline,
    pub(crate) path_tiles: wgpu::RenderPipeline,
    pub(crate) underlines: wgpu::RenderPipeline,
    pub(crate) mono_sprites: wgpu::RenderPipeline,
    pub(crate) subpixel_sprites: Option<wgpu::RenderPipeline>,
    pub(crate) poly_sprites: wgpu::RenderPipeline,
    #[allow(dead_code)]
    pub(crate) premultiplied_alpha: bool,
}

pub(crate) struct WgpuBindGroupLayouts {
    pub(crate) fast_rounded_clip: crate::fast::rounded_clip::Bindings,
    pub(crate) globals: wgpu::BindGroupLayout,
    pub(crate) instances: wgpu::BindGroupLayout,
    pub(crate) path_tiles: wgpu::BindGroupLayout,
    pub(crate) texture: wgpu::BindGroupLayout,
}

impl WgpuRendererCore {
    pub(crate) fn create_bind_group_layouts(
        device: &wgpu::Device,
        uses_texture_instance_data: bool,
    ) -> WgpuBindGroupLayouts {
        let globals =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("globals_layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: NonZeroU64::new(
                                std::mem::size_of::<GlobalParams>() as u64
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: NonZeroU64::new(
                                std::mem::size_of::<GammaParams>() as u64
                            ),
                        },
                        count: None,
                    },
                ],
            });

        let instance_data_entry = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: if uses_texture_instance_data {
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Uint,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                }
            } else {
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                }
            },
            count: None,
        };

        let instances = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("instances_layout"),
            entries: &[instance_data_entry],
        });

        // Path tiles read their curves and paints too. The texture transport
        // reads all three from the one instance texture.
        let path_tiles = if uses_texture_instance_data {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("path_tiles_layout"),
                entries: &[instance_data_entry],
            })
        } else {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("path_tiles_layout"),
                entries: &[
                    instance_data_entry,
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        ..instance_data_entry
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        ..instance_data_entry
                    },
                ],
            })
        };

        let texture = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("texture_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        WgpuBindGroupLayouts {
            fast_rounded_clip: crate::fast::rounded_clip::Bindings::new(device),
            globals,
            instances,
            path_tiles,
            texture,
        }
    }

    /// Renderers take their pipelines from `fast::pipeline_cache`; tests
    /// build them directly.
    #[cfg(test)]
    pub(crate) fn create_pipelines(
        device: &wgpu::Device,
        layouts: &WgpuBindGroupLayouts,
        surface_format: wgpu::TextureFormat,
        alpha_mode: wgpu::CompositeAlphaMode,
        dual_source_blending: bool,
        uses_texture_instance_data: bool,
    ) -> WgpuPipelines {
        let modules =
            Self::create_shader_modules(device, dual_source_blending, uses_texture_instance_data);
        Self::create_pipelines_with_modules(device, layouts, &modules, surface_format, alpha_mode)
    }

    /// The shader modules on their own, so that the pipelines for another
    /// alpha mode reuse them (`fast::pipeline_cache`).
    pub(crate) fn create_shader_modules(
        device: &wgpu::Device,
        dual_source_blending: bool,
        uses_texture_instance_data: bool,
    ) -> WgpuShaderModules {
        // Diagnostic guard: verify the device actually has
        // DUAL_SOURCE_BLENDING. We have a crash report (ZED-5G1) where a
        // feature mismatch caused a wgpu-hal abort, but we haven't
        // identified the code path that produces the mismatch. This
        // guard prevents the crash and logs more evidence.
        // Remove this check once:
        // a) We find and fix the root cause, or
        // b) There are no reports of this warning appearing for some time.
        let device_has_feature = device
            .features()
            .contains(wgpu::Features::DUAL_SOURCE_BLENDING);
        if dual_source_blending && !device_has_feature {
            log::error!(
                "BUG: dual_source_blending flag is true but device does not \
                 have DUAL_SOURCE_BLENDING enabled (device features: {:?}). \
                 Falling back to mono text rendering. Please report this at \
                 https://github.com/zed-industries/zed/issues",
                device.features(),
            );
        }
        let dual_source_blending = dual_source_blending && device_has_feature;

        let (shader_source, subpixel_shader_source) = if uses_texture_instance_data {
            (WEBGL_SHADERS, SUBPIXEL_WEBGL_SHADERS)
        } else {
            (STORAGE_BUFFER_SHADERS, SUBPIXEL_STORAGE_BUFFER_SHADERS)
        };
        // Naga translates both modules at once (see `fast::parallel`).
        let mut sources = vec![("gpui_shaders", shader_source)];
        if dual_source_blending {
            sources.push(("gpui_subpixel_shaders", subpixel_shader_source));
        }
        let mut modules = crate::fast::parallel::map(&sources, |&(label, source)| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: crate::fast::rounded_clip::shader_source(source),
            })
        })
        .into_iter();
        let main = modules
            .next()
            .expect("the main shader module is always built");
        let subpixel = modules.next();
        WgpuShaderModules { main, subpixel }
    }

    pub(crate) fn create_pipelines_with_modules(
        device: &wgpu::Device,
        layouts: &WgpuBindGroupLayouts,
        modules: &WgpuShaderModules,
        surface_format: wgpu::TextureFormat,
        alpha_mode: wgpu::CompositeAlphaMode,
    ) -> WgpuPipelines {
        let shader_module = &modules.main;
        let subpixel_shader_module = &modules.subpixel;
        let premultiplied_alpha = alpha_mode == wgpu::CompositeAlphaMode::PreMultiplied;
        let blend_mode = if premultiplied_alpha {
            wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING
        } else {
            wgpu::BlendState::ALPHA_BLENDING
        };

        let color_target = wgpu::ColorTargetState {
            format: surface_format,
            blend: Some(blend_mode),
            write_mask: wgpu::ColorWrites::ALL,
        };

        let create_pipeline = |name: &str,
                               vs_entry: &str,
                               fs_entry: &str,
                               globals_layout: &wgpu::BindGroupLayout,
                               data_layout: &wgpu::BindGroupLayout,
                               texture_layout: Option<&wgpu::BindGroupLayout>,
                               topology: wgpu::PrimitiveTopology,
                               color_targets: &[Option<wgpu::ColorTargetState>],
                               depth_write_enabled: bool,
                               module: &wgpu::ShaderModule| {
            let mut bind_group_layouts = vec![Some(globals_layout), Some(data_layout)];
            bind_group_layouts.extend(texture_layout.map(Some));
            crate::fast::rounded_clip::pipeline_layouts(&mut bind_group_layouts, layouts);
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(&format!("{name}_layout")),
                bind_group_layouts: &bind_group_layouts,
                immediate_size: 0,
            });

            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some(vs_entry),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some(fs_entry),
                    targets: color_targets,
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology,
                    strip_index_format: None,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    polygon_mode: wgpu::PolygonMode::Fill,
                    unclipped_depth: false,
                    conservative: false,
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(depth_write_enabled),
                    depth_compare: Some(wgpu::CompareFunction::Greater),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };

        // The driver compiles each pipeline as it is created, which takes
        // most of the time before the first frame with a cold shader cache. The pipelines
        // are independent, so they compile on threads of their own (see `fast::parallel`).
        struct PipelineSpec<'a> {
            name: &'static str,
            vs_entry: &'static str,
            fs_entry: &'static str,
            data_layout: &'a wgpu::BindGroupLayout,
            texture_layout: Option<&'a wgpu::BindGroupLayout>,
            color_targets: &'a [Option<wgpu::ColorTargetState>],
            depth_write_enabled: bool,
            module: &'a wgpu::ShaderModule,
        }
        let blended_targets = [Some(color_target)];
        let opaque_targets = [Some(wgpu::ColorTargetState {
            format: surface_format,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let subpixel_targets = [Some(wgpu::ColorTargetState {
            format: surface_format,
            blend: Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Src1,
                    dst_factor: wgpu::BlendFactor::OneMinusSrc1,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                },
            }),
            write_mask: wgpu::ColorWrites::COLOR,
        })];
        let spec = |name, vs_entry, fs_entry, data_layout, texture_layout| PipelineSpec {
            name,
            vs_entry,
            fs_entry,
            data_layout,
            texture_layout,
            color_targets: &blended_targets,
            depth_write_enabled: false,
            module: shader_module,
        };
        let mut specs = vec![
            spec("quads", "vs_quad", "fs_quad", &layouts.instances, None),
            PipelineSpec {
                color_targets: &opaque_targets,
                depth_write_enabled: true,
                ..spec(
                    "opaque_quads",
                    "vs_opaque_quad",
                    "fs_opaque_quad",
                    &layouts.instances,
                    None,
                )
            },
            spec(
                "shadows",
                "vs_shadow",
                "fs_shadow",
                &layouts.instances,
                None,
            ),
            spec(
                "path_tiles",
                "vs_path_tile",
                "fs_path_tile",
                &layouts.path_tiles,
                None,
            ),
            spec(
                "underlines",
                "vs_underline",
                "fs_underline",
                &layouts.instances,
                None,
            ),
            spec(
                "mono_sprites",
                "vs_mono_sprite",
                "fs_mono_sprite",
                &layouts.instances,
                Some(&layouts.texture),
            ),
            spec(
                "poly_sprites",
                "vs_poly_sprite",
                "fs_poly_sprite",
                &layouts.instances,
                Some(&layouts.texture),
            ),
        ];
        if let Some(subpixel_module) = subpixel_shader_module {
            specs.push(PipelineSpec {
                color_targets: &subpixel_targets,
                module: subpixel_module,
                ..spec(
                    "subpixel_sprites",
                    "vs_mono_sprite",
                    "fs_subpixel_sprite",
                    &layouts.instances,
                    Some(&layouts.texture),
                )
            });
        }
        let mut pipelines = crate::fast::parallel::map(&specs, |spec| {
            create_pipeline(
                spec.name,
                spec.vs_entry,
                spec.fs_entry,
                &layouts.globals,
                spec.data_layout,
                spec.texture_layout,
                wgpu::PrimitiveTopology::TriangleStrip,
                spec.color_targets,
                spec.depth_write_enabled,
                spec.module,
            )
        })
        .into_iter();
        let mut next = || pipelines.next().expect("one pipeline per spec");

        WgpuPipelines {
            quads: next(),
            opaque_quads: next(),
            shadows: next(),
            path_tiles: next(),
            underlines: next(),
            mono_sprites: next(),
            poly_sprites: next(),
            subpixel_sprites: subpixel_shader_module.as_ref().map(|_| next()),
            premultiplied_alpha,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webgl_shader_is_valid_wgsl_without_storage_buffers() {
        assert!(!WEBGL_SHADERS.contains("var<storage"));
        validate_wgsl(WEBGL_SHADERS, naga::valid::Capabilities::empty());
    }

    #[test]
    fn storage_buffer_shader_is_valid_wgsl() {
        validate_wgsl(STORAGE_BUFFER_SHADERS, naga::valid::Capabilities::empty());
    }

    #[test]
    fn subpixel_storage_buffer_shader_is_valid_wgsl() {
        validate_wgsl(
            SUBPIXEL_STORAGE_BUFFER_SHADERS,
            naga::valid::Capabilities::DUAL_SOURCE_BLENDING,
        );
    }

    #[test]
    fn subpixel_webgl_shader_is_valid_wgsl_without_storage_buffers() {
        assert!(!SUBPIXEL_WEBGL_SHADERS.contains("var<storage"));
        validate_wgsl(
            SUBPIXEL_WEBGL_SHADERS,
            naga::valid::Capabilities::DUAL_SOURCE_BLENDING,
        );
    }

    fn validate_wgsl(source: &str, capabilities: naga::valid::Capabilities) {
        let module = naga::front::wgsl::parse_str(source).expect("shader should parse");
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), capabilities)
            .validate(&module)
            .expect("shader should validate");
    }
}
