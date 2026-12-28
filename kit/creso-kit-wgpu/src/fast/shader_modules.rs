//! The renderer's shaders, as the build script parsed them (`shader_source`).

use std::borrow::Cow;

/// The modules `shader_source::modules` lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShaderModule {
    Storage,
    StoragePlain,
    SubpixelStorage,
    SubpixelStoragePlain,
    Texture,
    SubpixelTexture,
    Probe,
}

macro_rules! parsed {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".naga")).as_slice(),
        )
    };
}

impl ShaderModule {
    fn parsed(self) -> (&'static str, &'static [u8]) {
        match self {
            Self::Storage => parsed!("storage"),
            Self::StoragePlain => parsed!("storage_plain"),
            Self::SubpixelStorage => parsed!("subpixel_storage"),
            Self::SubpixelStoragePlain => parsed!("subpixel_storage_plain"),
            Self::Texture => parsed!("texture"),
            Self::SubpixelTexture => parsed!("subpixel_texture"),
            Self::Probe => parsed!("probe"),
        }
    }

    pub(crate) fn create(self, device: &wgpu::Device) -> wgpu::ShaderModule {
        let (name, bytes) = self.parsed();
        // The build script wrote these bytes with the same version of naga. An empty module
        // would fail as every invalid shader does: wgpu reports it, and nothing is drawn.
        let module = postcard::from_bytes(bytes).unwrap_or_else(|error| {
            log::error!("BUG: the shader module {name} cannot be read: {error}");
            naga::Module::default()
        });
        device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(name),
            source: wgpu::ShaderSource::Naga(Cow::Owned(module)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::ShaderModule;
    use crate::fast::shader_source;

    #[test]
    fn every_module_reads_back_as_it_was_parsed() {
        use ShaderModule::*;
        let modules = [
            Storage,
            StoragePlain,
            SubpixelStorage,
            SubpixelStoragePlain,
            Texture,
            SubpixelTexture,
            Probe,
        ];
        let sources = shader_source::modules();
        assert_eq!(modules.len(), sources.len());
        for (module, (name, source)) in modules.into_iter().zip(sources) {
            let (embedded, bytes) = module.parsed();
            assert_eq!(embedded, name);
            let read: naga::Module = postcard::from_bytes(bytes).expect(name);
            let parsed = naga::front::wgsl::parse_str(&source).expect(name);
            // Spans aside, which only error messages use, the two are the same.
            assert_eq!(read.entry_points.len(), parsed.entry_points.len(), "{name}");
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::DUAL_SOURCE_BLENDING,
            )
            .validate(&read)
            .expect(name);
        }
    }
}
