//! Links the pinned static PDFium build into the extension's `plugin` executable.
//!
//! The archive comes from <https://github.com/paulocoutinhox/pdfium-lib> (release `PDFIUM_TAG`,
//! `macos.tgz`, a universal `libpdfium.a`). It is downloaded once, checked against
//! `PDFIUM_SHA256`, and cached next to the profile directories in the Cargo target directory, so
//! later builds work offline. Set `CRESO_PDFIUM_LIB_DIR` to a directory that contains
//! `libpdfium.a` to use a local build instead.

use std::env;
use std::error::Error;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest as _, Sha256};

const PDFIUM_TAG: &str = "7902";
const PDFIUM_URL: &str =
    "https://github.com/paulocoutinhox/pdfium-lib/releases/download/7902/macos.tgz";
const PDFIUM_SHA256: &str = "869c74a3676a1f38a86c625b3c68aa29c6ef32d1600d077a659aae73051f7d36";
const LIBRARY: &str = "libpdfium.a";

fn main() -> Result<(), Box<dyn Error>> {
    let mut out = io::stdout().lock();
    writeln!(out, "cargo:rerun-if-changed=build.rs")?;
    writeln!(out, "cargo:rerun-if-env-changed=CRESO_PDFIUM_LIB_DIR")?;
    if env::var("CARGO_CFG_TARGET_OS")? != "macos" {
        // No pinned PDFium for this platform yet: the crate builds as a stub (see src/lib.rs), so
        // `cargo build --workspace` keeps working there.
        return Ok(());
    }
    let directory = match env::var_os("CRESO_PDFIUM_LIB_DIR") {
        Some(directory) => PathBuf::from(directory),
        None => cached_library()?,
    };
    writeln!(
        out,
        "cargo:rustc-link-search=native={}",
        directory.display()
    )?;
    writeln!(out, "cargo:rustc-link-lib=static=pdfium")?;
    writeln!(out, "cargo:rustc-link-lib=dylib=c++")?;
    for framework in ["CoreFoundation", "CoreGraphics", "CoreText", "AppKit"] {
        writeln!(out, "cargo:rustc-link-lib=framework={framework}")?;
    }
    Ok(())
}

/// Directory holding the verified `libpdfium.a`, downloading it on first use.
fn cached_library() -> Result<PathBuf, Box<dyn Error>> {
    let cache = cache_root()?.join(format!("pdfium-{PDFIUM_TAG}"));
    let library = cache.join(LIBRARY);
    let marker = cache.join("verified-sha256");
    if library.is_file() && fs::read_to_string(&marker).is_ok_and(|text| text == PDFIUM_SHA256) {
        return Ok(cache);
    }
    fs::create_dir_all(&cache)?;
    let unique = format!("{}-{}", std::process::id(), env::var("TARGET")?);
    let archive = cache.join(format!("download-{unique}.tgz"));
    let status = Command::new("curl")
        .args([
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "--retry",
            "3",
        ])
        .arg("--output")
        .arg(&archive)
        .arg(PDFIUM_URL)
        .status()?;
    if !status.success() {
        let _ = fs::remove_file(&archive);
        return Err(format!("Could not download PDFium from {PDFIUM_URL}").into());
    }
    let digest = format!("{:x}", Sha256::digest(fs::read(&archive)?));
    if digest != PDFIUM_SHA256 {
        let _ = fs::remove_file(&archive);
        return Err(
            format!("PDFium checksum mismatch: expected {PDFIUM_SHA256}, got {digest}").into(),
        );
    }
    let staging = cache.join(format!("extract-{unique}"));
    fs::create_dir_all(&staging)?;
    let status = Command::new("tar")
        .arg("-xzf")
        .arg(&archive)
        .arg("-C")
        .arg(&staging)
        .arg(format!("release/lib/{LIBRARY}"))
        .status()?;
    let _ = fs::remove_file(&archive);
    if !status.success() {
        let _ = fs::remove_dir_all(&staging);
        return Err("Could not extract libpdfium.a".into());
    }
    fs::rename(staging.join("release/lib").join(LIBRARY), &library)?;
    let _ = fs::remove_dir_all(&staging);
    fs::write(&marker, PDFIUM_SHA256)?;
    Ok(cache)
}

/// The Cargo target directory (or its per-target subdirectory), derived from `OUT_DIR`.
fn cache_root() -> Result<PathBuf, Box<dyn Error>> {
    let out = PathBuf::from(env::var("OUT_DIR")?);
    // OUT_DIR is <target>/[<triple>/]<profile>/build/<package>-<hash>/out.
    let profile = out
        .ancestors()
        .find(|path| path.file_name().is_some_and(|name| name == "build"))
        .and_then(Path::parent)
        .ok_or("unexpected OUT_DIR layout")?;
    Ok(profile.parent().unwrap_or(profile).to_owned())
}
