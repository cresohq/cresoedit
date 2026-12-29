// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! The renderer's render pipelines, each built once, when it is needed or before.
//!
//! The driver compiles a pipeline as it is created. With a cold shader cache (the first start, or
//! after a driver update) that takes 10 to 70 ms each, more than everything else before the
//! window's first frame. So:
//!
//! - What a window's first frame is drawn with compiles on threads of its own while the program
//!   builds its interface. A frame waits only for the pipelines it draws with.
//! - Most pipelines exist twice. The plain one leaves out rounded clips, gradients, patterns and
//!   dashed borders, takes the driver half as long, and draws the same pixels wherever nothing of
//!   that is used. The full one draws everything.
//! - The others compile one after the other once the first frame is on the screen and are let go
//!   again: most windows never need them, and they take several MiB. A later frame that does
//!   makes them within a millisecond or two, because the driver keeps their code in its cache.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use gpui::{BorderStyle, Quad};

use crate::fast::bind_group_layouts::WgpuBindGroupLayouts;
use crate::fast::shader_modules::ShaderModule;
use crate::wgpu_renderer::DEPTH_FORMAT;

/// What a pipeline draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Draws {
    OpaqueQuads,
    Quads,
    MonoSprites,
    /// Drawn as [`Self::MonoSprites`] without dual-source blending.
    SubpixelSprites,
    PolySprites,
    Shadows,
    Underlines,
    PathTiles,
}

/// What windows are drawn with, in the order the first frame is likely to need it.
const DRAWS: [Draws; 8] = [
    Draws::Quads,
    Draws::MonoSprites,
    Draws::SubpixelSprites,
    Draws::PolySprites,
    Draws::Shadows,
    Draws::OpaqueQuads,
    Draws::Underlines,
    Draws::PathTiles,
];

/// The shader modules of a device, each created once.
pub(crate) struct WgpuShaderModules {
    device: wgpu::Device,
    subpixel: bool,
    texture_transport: bool,
    created: [OnceLock<wgpu::ShaderModule>; 4],
}

impl WgpuShaderModules {
    pub(crate) fn new(
        device: &wgpu::Device,
        dual_source_blending: bool,
        texture_transport: bool,
    ) -> Self {
        // A pipeline with dual-source blending on a device without it aborts the process.
        let subpixel = dual_source_blending
            && device
                .features()
                .contains(wgpu::Features::DUAL_SOURCE_BLENDING);
        if dual_source_blending && !subpixel {
            log::error!(
                "BUG: dual-source blending is on, but the device does not have it (features: \
                 {:?}); drawing text without subpixel antialiasing",
                device.features(),
            );
        }
        Self {
            device: device.clone(),
            subpixel,
            texture_transport,
            created: Default::default(),
        }
    }

    fn get(&self, subpixel: bool, plain: bool) -> &wgpu::ShaderModule {
        let (slot, module) = match (subpixel, plain, self.texture_transport) {
            (false, false, false) => (0, ShaderModule::Storage),
            (false, true, false) => (1, ShaderModule::StoragePlain),
            (true, false, false) => (2, ShaderModule::SubpixelStorage),
            (true, true, false) => (3, ShaderModule::SubpixelStoragePlain),
            (false, _, true) => (0, ShaderModule::Texture),
            (true, _, true) => (2, ShaderModule::SubpixelTexture),
        };
        self.created[slot].get_or_init(|| module.create(&self.device))
    }
}

/// The pipelines for one kind of render target.
pub(crate) struct WgpuPipelines {
    modules: Arc<WgpuShaderModules>,
    layouts: WgpuBindGroupLayouts,
    surface_format: wgpu::TextureFormat,
    pub(crate) premultiplied_alpha: bool,
    /// Pipelines of the same shaders for another blend state. The driver finds their code in its
    /// cache once these are compiled, so each waits for its counterpart instead of compiling
    /// the same code at the same time.
    same_code: Option<Arc<WgpuPipelines>>,
    /// By [`Draws`], the full and the plain one.
    built: [[OnceLock<wgpu::RenderPipeline>; 2]; DRAWS.len()],
    next: AtomicUsize,
    completed: AtomicBool,
    /// Draws everything with the full pipelines, for the tests to compare with.
    #[cfg(test)]
    pub(crate) full_only: bool,
}

impl WgpuPipelines {
    pub(crate) fn new(
        modules: Arc<WgpuShaderModules>,
        layouts: WgpuBindGroupLayouts,
        surface_format: wgpu::TextureFormat,
        alpha_mode: wgpu::CompositeAlphaMode,
        same_code: Option<Arc<WgpuPipelines>>,
    ) -> Self {
        Self {
            modules,
            layouts,
            surface_format,
            premultiplied_alpha: alpha_mode == wgpu::CompositeAlphaMode::PreMultiplied,
            same_code,
            built: Default::default(),
            next: AtomicUsize::new(0),
            completed: AtomicBool::new(false),
            #[cfg(test)]
            full_only: false,
        }
    }

    /// The pipeline for `draws`, compiled now if no thread got to it yet. `plain` asks for the
    /// one that draws no rounded clips, and no quads that are not [`is_plain`].
    pub(crate) fn get(&self, draws: Draws, plain: bool) -> &wgpu::RenderPipeline {
        let (draws, plain) = self.variant(draws, plain);
        self.built[draws as usize][plain as usize].get_or_init(|| {
            if let Some(same_code) = &self.same_code {
                same_code.get(draws, plain);
            }
            self.build(draws, plain, &self.modules)
        })
    }

    /// Which pipeline draws `draws` on this device.
    fn variant(&self, draws: Draws, plain: bool) -> (Draws, bool) {
        let draws = match draws {
            Draws::SubpixelSprites if !self.modules.subpixel => Draws::MonoSprites,
            draws => draws,
        };
        let plain = match draws {
            // Never clipped or filled with anything but a color.
            Draws::OpaqueQuads => true,
            // Paths may be filled with gradients.
            Draws::PathTiles => false,
            _ => plain,
        } && !self.modules.texture_transport;
        #[cfg(test)]
        let plain = plain && !self.full_only;
        (draws, plain)
    }

    /// Compiles what a first frame is likely drawn with on threads of its own.
    pub(crate) fn prepare(self: &Arc<Self>) {
        // Paths are rare, and take the longest.
        let likely = DRAWS.len() - 1;
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        for _ in 0..threads.min(likely) {
            let pipelines = Arc::clone(self);
            spawn(move || {
                while let Some(&draws) =
                    DRAWS[..likely].get(pipelines.next.fetch_add(1, Ordering::Relaxed))
                {
                    pipelines.get(draws, true);
                }
            });
        }
    }

    /// Has the driver compile the pipelines nothing needed yet into its cache, one after the
    /// other on one thread. Called after every frame; only the first call does something.
    pub(crate) fn complete(self: &Arc<Self>) {
        if self.completed.load(Ordering::Relaxed) || self.completed.swap(true, Ordering::Relaxed) {
            return;
        }
        // The code of the counterpart serves both.
        if let Some(same_code) = &self.same_code {
            return same_code.complete();
        }
        let pipelines = Arc::clone(self);
        spawn(move || {
            // Many windows draw paths soon after their first frame.
            pipelines.get(Draws::PathTiles, false);
            let own = &pipelines.modules;
            let modules = WgpuShaderModules::new(&own.device, own.subpixel, own.texture_transport);
            for draws in DRAWS {
                for plain in [true, false] {
                    let built = &pipelines.built[draws as usize][plain as usize];
                    if pipelines.variant(draws, plain) == (draws, plain) && built.get().is_none() {
                        drop(pipelines.build(draws, plain, &modules));
                    }
                }
            }
        });
    }

    fn build(
        &self,
        draws: Draws,
        plain: bool,
        modules: &WgpuShaderModules,
    ) -> wgpu::RenderPipeline {
        let started = std::time::Instant::now();
        let layouts = &self.layouts;
        let instances = &layouts.instances;
        let (vs_entry, fs_entry, data_layout, texture_layout) = match draws {
            Draws::OpaqueQuads => ("vs_opaque_quad", "fs_opaque_quad", instances, None),
            Draws::Quads => ("vs_quad", "fs_quad", instances, None),
            Draws::MonoSprites => (
                "vs_mono_sprite",
                "fs_mono_sprite",
                instances,
                Some(&layouts.texture),
            ),
            Draws::SubpixelSprites => (
                "vs_mono_sprite",
                "fs_subpixel_sprite",
                instances,
                Some(&layouts.texture),
            ),
            Draws::PolySprites => (
                "vs_poly_sprite",
                "fs_poly_sprite",
                instances,
                Some(&layouts.texture),
            ),
            Draws::Shadows => ("vs_shadow", "fs_shadow", instances, None),
            Draws::Underlines => ("vs_underline", "fs_underline", instances, None),
            Draws::PathTiles => ("vs_path_tile", "fs_path_tile", &layouts.path_tiles, None),
        };
        let device = &modules.device;
        let module = modules.get(draws == Draws::SubpixelSprites, plain);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(vs_entry),
            bind_group_layouts: &[
                Some(&layouts.globals),
                Some(data_layout),
                texture_layout,
                Some(&layouts.fast_rounded_clip.layout),
            ],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(fs_entry),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some(vs_entry),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some(fs_entry),
                targets: &[Some(self.color_target(draws))],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(draws == Draws::OpaqueQuads),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        log::debug!(
            "Built the pipeline {draws:?} (plain: {plain}, premultiplied: {}) in {:?}",
            self.premultiplied_alpha,
            started.elapsed()
        );
        pipeline
    }

    fn color_target(&self, draws: Draws) -> wgpu::ColorTargetState {
        let (blend, write_mask) = match draws {
            Draws::OpaqueQuads => (None, wgpu::ColorWrites::ALL),
            Draws::SubpixelSprites => (
                Some(wgpu::BlendState {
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
                wgpu::ColorWrites::COLOR,
            ),
            _ if self.premultiplied_alpha => (
                Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                wgpu::ColorWrites::ALL,
            ),
            _ => (
                Some(wgpu::BlendState::ALPHA_BLENDING),
                wgpu::ColorWrites::ALL,
            ),
        };
        wgpu::ColorTargetState {
            format: self.surface_format,
            blend,
            write_mask,
        }
    }
}

/// Runs `work` on a thread. Without one, frames compile what they draw with themselves.
fn spawn(work: impl FnOnce() + Send + 'static) {
    let thread = std::thread::Builder::new()
        .name("gpui-pipelines".into())
        // Shader compilers recurse; give them a main thread's stack.
        .stack_size(8 << 20)
        .spawn(work);
    if let Err(error) = thread {
        log::warn!("No thread to compile pipelines on: {error}");
    }
}

/// Whether the plain pipeline draws `quads` right: filled with one color, borders not dashed.
pub(crate) fn is_plain(quads: &[Quad]) -> bool {
    quads
        .iter()
        .all(|quad| quad.border_style == BorderStyle::Solid && quad.background.as_solid().is_some())
}
