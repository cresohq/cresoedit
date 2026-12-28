//! Parses the renderer's WGSL shaders into the form wgpu works with, for
//! `fast::shader_modules` to embed. A program then neither carries the parser nor runs it at
//! every start.

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
#[path = "src/fast/shader_source.rs"]
mod shader_source;

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=src/fast/shader_source.rs");
    for file in [
        "shaders",
        "shaders_storage",
        "shaders_subpixel",
        "shaders_webgl",
    ] {
        println!("cargo::rerun-if-changed=src/{file}.wgsl");
    }
    let folder = std::path::PathBuf::from(std::env::var("OUT_DIR")?);
    for (name, source) in shader_source::modules() {
        let module = naga::front::wgsl::parse_str(&source)
            .map_err(|error| format!("{name}: {}", error.emit_to_string(&source)))?;
        std::fs::write(
            folder.join(format!("{name}.naga")),
            postcard::to_stdvec(&module)?,
        )?;
    }
    Ok(())
}

/// The crate is empty on the other systems.
#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
fn main() {
    println!("cargo::rerun-if-changed=build.rs");
}
