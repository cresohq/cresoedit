// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
#![allow(clippy::disallowed_methods, reason = "build scripts are exempt")]

#[cfg(target_os = "macos")]
#[path = "src/fast/rounded_clip_shader.rs"]
mod fast_rounded_clip_shader;

fn main() {
    // docs.rs builds Apple targets on a Linux host, which has no Metal compiler.
    // Rustdoc only needs the files that `metal_renderer` includes to exist.
    println!("cargo:rerun-if-env-changed=DOCS_RS");
    if std::env::var_os("DOCS_RS").is_some() {
        write_placeholder_shaders();
        return;
    }

    #[cfg(target_os = "macos")]
    apple_build::run();
}

fn write_placeholder_shaders() {
    let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR is set"));
    let path = out_dir.join("stitched_shaders.metal");
    std::fs::write(&path, [])
        .unwrap_or_else(|error| panic!("failed to write {}: {error}", path.display()));
}

#[cfg(target_os = "macos")]
mod apple_build {
    use std::{
        env,
        path::{Path, PathBuf},
    };

    use cbindgen::Config;

    pub(super) fn run() {
        let header_path = generate_shader_bindings();

        emit_stitched_shaders(&header_path);
    }

    fn generate_shader_bindings() -> PathBuf {
        let output_path = PathBuf::from(env::var("OUT_DIR").unwrap()).join("scene.h");

        let gpui_dir = find_gpui_crate_dir();

        let mut config = Config {
            include_guard: Some("SCENE_H".into()),
            language: cbindgen::Language::C,
            no_includes: true,
            ..Default::default()
        };
        config.export.include.extend([
            "Bounds".into(),
            "Corners".into(),
            "Edges".into(),
            "Size".into(),
            "Pixels".into(),
            "Hsla".into(),
            "ContentMask".into(),
            "Uniforms".into(),
            "AtlasTile".into(),
            "GlobalInputIndex".into(),
            "PathTileInputIndex".into(),
            "PathTile".into(),
            "PathCurve".into(),
            "PathPaint".into(),
            "ShadowInputIndex".into(),
            "Shadow".into(),
            "QuadInputIndex".into(),
            "Underline".into(),
            "UnderlineInputIndex".into(),
            "Quad".into(),
            "BorderStyle".into(),
            "SpriteInputIndex".into(),
            "MonochromeSprite".into(),
            "PolychromeSprite".into(),
            "TransformationMatrix".into(),
        ]);
        config.no_includes = true;
        config.enumeration.prefix_with_name = true;

        let mut builder = cbindgen::Builder::new();

        let crate_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());

        // Source files from gpui that define types used in shaders
        let gpui_src_paths = [
            gpui_dir.join("src/scene.rs"),
            gpui_dir.join("src/geometry.rs"),
            gpui_dir.join("src/color.rs"),
            gpui_dir.join("src/window.rs"),
            gpui_dir.join("src/platform.rs"),
        ];

        // Source files from this crate
        let local_src_paths = [crate_dir.join("src/metal_renderer.rs")];

        for src_path in gpui_src_paths.iter().chain(local_src_paths.iter()) {
            println!("cargo:rerun-if-changed={}", src_path.display());
            builder = builder.with_src(src_path);
        }

        builder
            .with_config(config)
            .generate()
            .expect("Unable to generate bindings")
            .write_to_file(&output_path);

        output_path
    }

    /// Returns the source directory of the `gpui` package that Cargo resolved,
    /// including one replaced with `[patch]`.
    ///
    /// `gpui` declares `links = "creso-kit-engine"`, and its build script passes its
    /// manifest directory as `root` metadata, which Cargo exposes here as
    /// `DEP_CRESO_KIT_ENGINE_ROOT`. A build script must not run `cargo metadata` instead:
    /// the outer Cargo holds the package cache lock that the nested command
    /// waits for.
    fn find_gpui_crate_dir() -> PathBuf {
        println!("cargo::rerun-if-env-changed=DEP_CRESO_KIT_ENGINE_ROOT");
        let root = env::var_os("DEP_CRESO_KIT_ENGINE_ROOT")
            .expect("gpui's build script passes its source directory as `root` metadata");
        PathBuf::from(root)
    }

    /// The app compiles the shaders at startup: we need to "stitch" the shaders file with the generated header
    /// so that it is self-contained.
    fn emit_stitched_shaders(header_path: &Path) {
        fn stitch_header(header: &Path, shader_path: &Path) -> std::io::Result<PathBuf> {
            let header_contents = std::fs::read_to_string(header)?;
            let shader_contents =
                crate::fast_rounded_clip_shader::source(&std::fs::read_to_string(shader_path)?);
            let stitched_contents = format!("{header_contents}\n{shader_contents}");
            let out_path =
                PathBuf::from(env::var("OUT_DIR").unwrap()).join("stitched_shaders.metal");
            std::fs::write(&out_path, stitched_contents)?;
            Ok(out_path)
        }
        let shader_source_path = "./src/shaders.metal";
        let shader_path = PathBuf::from(shader_source_path);
        stitch_header(header_path, &shader_path).unwrap();
        println!("cargo:rerun-if-changed={shader_source_path}");
    }
}
