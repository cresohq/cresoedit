// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! Everything gpui-fast adds to the wgpu renderer lives under this module.
//!
//! The rest of this crate is kept as close to upstream GPUI (Zed's
//! `crates/gpui_renderer_wgpu`) as possible, so that pulling in upstream changes stays
//! a matter of merging rather than of rewriting. Upstream files only *call
//! into* this module: a field holding this module's state, a line forwarding a
//! call to it. The logic itself — data structures, algorithms, bookkeeping,
//! tests — is written here, one file per topic.

pub(crate) mod atlas;
pub(crate) mod bind_group_layouts;
pub(crate) mod bind_groups;
pub(crate) mod colr_v1;
pub(crate) mod composition;
pub(crate) mod damage;
#[cfg(test)]
mod damaged_fonts;
pub(crate) mod damaged_glyph;
pub(crate) mod dynamic_textures;
pub(crate) mod frame;
pub(crate) mod globals;
pub(crate) mod instance_sizing;
pub(crate) mod layers;
pub(crate) mod limits;
pub(crate) mod pass_state;
pub(crate) mod pipeline_cache;
pub(crate) mod pipelines;
pub(crate) mod recovery;
pub(crate) mod rounded_clip;
pub(crate) mod shader_modules;
#[cfg(test)]
pub(crate) mod shader_source;
pub(crate) mod surface_config;
pub(crate) mod synthetic_italic;
pub(crate) mod vertex_storage_probe;
#[cfg(target_os = "linux")]
pub(crate) mod vulkan_drivers;
#[cfg(target_os = "linux")]
pub(crate) mod vulkan_instance;
pub(crate) mod wgpu_context;
