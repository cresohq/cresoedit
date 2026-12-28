//! CresoEdit patch: shader modules and render pipelines shared by every renderer of a GPU
//! context.
//!
//! Each renderer used to build its own shader modules and pipelines: the window, every
//! composition surface of it (Wayland subsurfaces), every popup and menu, and the window
//! again when its alpha mode changes (Wayland windows start transparent and turn opaque once
//! the compositor draws the decorations). Pipelines only depend on the device and on
//! [`PipelineKey`], and wgpu deduplicates bind group layouts with the same entries, so a
//! pipeline built for one renderer accepts the bind groups of every other renderer on the
//! device. The shader modules do not depend on the target at all. Built once per device,
//! naga translates the shaders once and the driver compiles each pipeline once
//! (cresohq/cresoedit#627).

use std::sync::Arc;

use parking_lot::Mutex;

use crate::wgpu_renderer::{WgpuPipelines, WgpuShaderModules};

/// What a set of pipelines depends on besides the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PipelineKey {
    pub(crate) surface_format: wgpu::TextureFormat,
    pub(crate) alpha_mode: wgpu::CompositeAlphaMode,
    pub(crate) dual_source_blending: bool,
    pub(crate) uses_texture_instance_data: bool,
}

/// The shader modules and pipelines built on one device. Lives on the `WgpuContext`, so a
/// recovered device starts without any.
#[derive(Clone, Default)]
pub(crate) struct SharedPipelines {
    /// By dual-source blending and texture instance data.
    pub(crate) modules: KeyedCache<(bool, bool), WgpuShaderModules>,
    pub(crate) pipelines: KeyedCache<PipelineKey, WgpuPipelines>,
}

/// Values built once per key and shared. A device needs a handful of keys at most.
pub(crate) struct KeyedCache<K, V> {
    built: Arc<Mutex<Vec<(K, Arc<V>)>>>,
}

impl<K, V> Clone for KeyedCache<K, V> {
    fn clone(&self) -> Self {
        Self {
            built: Arc::clone(&self.built),
        }
    }
}

impl<K, V> Default for KeyedCache<K, V> {
    fn default() -> Self {
        Self {
            built: Arc::default(),
        }
    }
}

impl<K: PartialEq + std::fmt::Debug, V> KeyedCache<K, V> {
    /// The value for `key`, built with `build` the first time it is asked for.
    pub(crate) fn get_or_build(&self, key: K, build: impl FnOnce() -> V) -> Arc<V> {
        let mut built = self.built.lock();
        if let Some((_, value)) = built.iter().find(|(built_key, _)| *built_key == key) {
            return Arc::clone(value);
        }
        log::debug!("Building GPU objects for {key:?}");
        let value = Arc::new(build());
        built.push((key, Arc::clone(&value)));
        value
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::Arc;

    use super::KeyedCache;

    #[test]
    fn values_are_built_once_per_key() {
        let cache = KeyedCache::default();
        let builds = Cell::new(0);
        let build = |value| {
            builds.set(builds.get() + 1);
            value
        };

        let first = cache.get_or_build("premultiplied", || build(1));
        let again = cache.get_or_build("premultiplied", || build(2));
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(builds.get(), 1);

        let other = cache.get_or_build("opaque", || build(3));
        assert_eq!(*other, 3);
        assert_eq!(builds.get(), 2);
    }

    #[test]
    fn clones_share_the_built_values() {
        let cache = KeyedCache::default();
        let clone = cache.clone();
        let first = cache.get_or_build(1, || "first");
        let shared = clone.get_or_build(1, || "second");
        assert!(Arc::ptr_eq(&first, &shared));
    }
}
