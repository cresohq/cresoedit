//! Provides the pinned PDFium build for the extension's `plugin` executable.
//!
//! - **macOS:** links the static `libpdfium.a` from <https://github.com/paulocoutinhox/pdfium-lib>
//!   (release 7902, `macos.tgz`, universal).
//! - **Linux:** <https://github.com/bblanchon/pdfium-binaries> (release `chromium/7881`,
//!   `pdfium-linux-x64.tgz` / `pdfium-linux-arm64.tgz`) only ships a shared `libpdfium.so`. Its
//!   path is passed to the crate as `CRESO_PDFIUM_LIBRARY`; the crate embeds the file and loads
//!   it from memory at startup, so the package stays one executable.
//! - **Windows:** the same project's `pdfium-win-x64.tgz` ships `bin/pdfium.dll`, embedded the
//!   same way and loaded from a verified copy in the temporary folder.
//!
//! Each archive is downloaded once, checked against its pinned SHA-256, and cached next to the
//! profile directories in the Cargo target directory, so later builds work offline. Set
//! `CRESO_PDFIUM_LIB_DIR` to a directory that contains `libpdfium.a` (macOS), `libpdfium.so`
//! (Linux), or `pdfium.dll` (Windows) to use a local build instead.

use std::env;
use std::error::Error;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest as _, Sha256};

/// A pinned PDFium archive and the library inside it.
struct Pin {
    /// Cache directory name below the target directory.
    cache: &'static str,
    url: &'static str,
    sha256: &'static str,
    /// Path of the library inside the archive.
    member: &'static str,
    /// File name of the library.
    library: &'static str,
}

const MACOS: Pin = Pin {
    cache: "pdfium-7902",
    url: "https://github.com/paulocoutinhox/pdfium-lib/releases/download/7902/macos.tgz",
    sha256: "869c74a3676a1f38a86c625b3c68aa29c6ef32d1600d077a659aae73051f7d36",
    member: "release/lib/libpdfium.a",
    library: "libpdfium.a",
};

const LINUX_X86_64: Pin = Pin {
    cache: "pdfium-7881-linux-x64",
    url: "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/7881/pdfium-linux-x64.tgz",
    sha256: "1470e21b8b4a3b4ad7f85684e2da11d94f3b69a86d81dee11b9b6709d927ac1d",
    member: "lib/libpdfium.so",
    library: "libpdfium.so",
};

const LINUX_AARCH64: Pin = Pin {
    cache: "pdfium-7881-linux-arm64",
    url: "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/7881/pdfium-linux-arm64.tgz",
    sha256: "ee7f7b7d5468958336a818c1cd580bdd20972846b7377b13f9a923d92d1d4674",
    member: "lib/libpdfium.so",
    library: "libpdfium.so",
};

const WINDOWS_X86_64: Pin = Pin {
    cache: "pdfium-7881-win-x64",
    url: "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/7881/pdfium-win-x64.tgz",
    sha256: "73cc0de638ac2095e7445bf56a38200a5b7c7ca0e9f4ba144598f2457377ac08",
    member: "bin/pdfium.dll",
    library: "pdfium.dll",
};

fn main() -> Result<(), Box<dyn Error>> {
    let mut out = io::stdout().lock();
    writeln!(out, "cargo:rerun-if-changed=build.rs")?;
    writeln!(out, "cargo:rerun-if-env-changed=CRESO_PDFIUM_LIB_DIR")?;
    // Set when this target has a pinned PDFium; without it the crate builds as a stub.
    writeln!(out, "cargo::rustc-check-cfg=cfg(pdfium)")?;
    let os = env::var("CARGO_CFG_TARGET_OS")?;
    let arch = env::var("CARGO_CFG_TARGET_ARCH")?;
    let pin = match (os.as_str(), arch.as_str()) {
        ("macos", _) => &MACOS,
        ("linux", "x86_64") => &LINUX_X86_64,
        ("linux", "aarch64") => &LINUX_AARCH64,
        ("windows", "x86_64") => &WINDOWS_X86_64,
        // No pinned PDFium for this platform yet: the crate builds as a stub (see src/lib.rs), so
        // `cargo build --workspace` keeps working there.
        _ => return Ok(()),
    };
    writeln!(out, "cargo:rustc-cfg=pdfium")?;
    let directory = match env::var_os("CRESO_PDFIUM_LIB_DIR") {
        Some(directory) => PathBuf::from(directory),
        None => cached_library(pin)?,
    };
    if os == "linux" || os == "windows" {
        let library = directory.join(pin.library);
        writeln!(out, "cargo:rerun-if-changed={}", library.display())?;
        writeln!(
            out,
            "cargo:rustc-env=CRESO_PDFIUM_LIBRARY={}",
            library.display()
        )?;
        return Ok(());
    }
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

/// Directory holding the verified library of `pin`, downloading it on first use.
fn cached_library(pin: &Pin) -> Result<PathBuf, Box<dyn Error>> {
    let cache = cache_root()?.join(pin.cache);
    let library = cache.join(pin.library);
    let marker = cache.join("verified-sha256");
    if library.is_file() && fs::read_to_string(&marker).is_ok_and(|text| text == pin.sha256) {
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
        .arg(pin.url)
        .status()?;
    if !status.success() {
        let _ = fs::remove_file(&archive);
        return Err(format!("Could not download PDFium from {}", pin.url).into());
    }
    let digest = format!("{:x}", Sha256::digest(fs::read(&archive)?));
    if digest != pin.sha256 {
        let _ = fs::remove_file(&archive);
        return Err(format!(
            "PDFium checksum mismatch: expected {}, got {digest}",
            pin.sha256
        )
        .into());
    }
    let staging = cache.join(format!("extract-{unique}"));
    fs::create_dir_all(&staging)?;
    let status = tar_command()
        .arg("-xzf")
        .arg(&archive)
        .arg("-C")
        .arg(&staging)
        .arg(pin.member)
        .status()?;
    let _ = fs::remove_file(&archive);
    if !status.success() {
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("Could not extract {}", pin.library).into());
    }
    fs::rename(staging.join(pin.member), &library)?;
    let _ = fs::remove_dir_all(&staging);
    fs::write(&marker, pin.sha256)?;
    Ok(cache)
}

/// `tar` for extracting: Windows' own `tar.exe` there, since a GNU `tar` from Git Bash or MSYS2
/// earlier on `PATH` reads `C:\…` archive paths as a remote host.
fn tar_command() -> Command {
    // The build script runs on the host, so this checks the host, not the target.
    if cfg!(windows)
        && let Some(root) = env::var_os("SystemRoot")
    {
        return Command::new(PathBuf::from(root).join("System32").join("tar.exe"));
    }
    Command::new("tar")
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
