//! Binds PDFium for this process: statically linked on macOS, embedded and loaded from memory on
//! Linux, embedded and loaded from a verified copy in the temporary folder on Windows (see
//! `build.rs`).

use std::error::Error;

use pdfium_render::prelude::Pdfium;

/// Binds the statically linked PDFium.
///
/// # Errors
/// Fails when PDFium is already bound in this process.
#[cfg(target_os = "macos")]
pub(crate) fn bind() -> Result<Pdfium, Box<dyn Error>> {
    Ok(Pdfium::new(Pdfium::bind_to_statically_linked_library()?))
}

/// The pinned `libpdfium.so`, embedded so the package stays one executable.
#[cfg(target_os = "linux")]
static LIBRARY: &[u8] = include_bytes!(env!("CRESO_PDFIUM_LIBRARY"));

/// Loads the embedded PDFium from an anonymous in-memory file. Falls back to a temporary file
/// (removed again once loaded) where memory files cannot be mapped as executable code.
///
/// # Errors
/// Fails when no copy of the library can be written or loaded, or PDFium is already bound.
#[cfg(target_os = "linux")]
pub(crate) fn bind() -> Result<Pdfium, Box<dyn Error>> {
    match bind_from_memory() {
        Ok(pdfium) => Ok(pdfium),
        Err(error) => bind_from_temporary_file().map_err(|fallback| {
            format!("in-memory copy: {error}; temporary file: {fallback}").into()
        }),
    }
}

#[cfg(target_os = "linux")]
fn bind_from_memory() -> Result<Pdfium, Box<dyn Error>> {
    use std::io::Write as _;
    use std::os::fd::AsRawFd as _;

    use rustix::fs::{MemfdFlags, memfd_create};

    let mut file = std::fs::File::from(memfd_create("libpdfium.so", MemfdFlags::CLOEXEC)?);
    file.write_all(LIBRARY)?;
    // The dynamic loader maps the library; the descriptor can be closed afterwards.
    let bindings = Pdfium::bind_to_library(format!("/proc/self/fd/{}", file.as_raw_fd()))?;
    Ok(Pdfium::new(bindings))
}

#[cfg(target_os = "linux")]
fn bind_from_temporary_file() -> Result<Pdfium, Box<dyn Error>> {
    use std::io::Write as _;

    let mut file = tempfile::Builder::new()
        .prefix("creso-pdfium-")
        .suffix(".so")
        .tempfile()?;
    file.write_all(LIBRARY)?;
    file.as_file().sync_all()?;
    let bindings = Pdfium::bind_to_library(file.path())?;
    Ok(Pdfium::new(bindings))
}

#[cfg(any(windows, test))]
mod library_copy;

/// The pinned `pdfium.dll`, embedded so the package stays one executable.
#[cfg(windows)]
static LIBRARY: &[u8] = include_bytes!(env!("CRESO_PDFIUM_LIBRARY"));

/// Loads the embedded PDFium from a copy in the temporary folder. Windows cannot map a library
/// from memory, so the copy stays there (named after its contents) for later starts.
///
/// # Errors
/// Fails when the copy cannot be written or loaded, or PDFium is already bound.
#[cfg(windows)]
pub(crate) fn bind() -> Result<Pdfium, Box<dyn Error>> {
    let copy = library_copy::LibraryCopy::open(&std::env::temp_dir(), LIBRARY)?;
    // The verified copy stays locked against writes until the loader has mapped it.
    let bindings = Pdfium::bind_to_library(copy.path())?;
    drop(copy);
    Ok(Pdfium::new(bindings))
}
