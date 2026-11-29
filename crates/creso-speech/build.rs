//! Link Apple compiler-rt so Metal Whisper objects resolve `__isPlatformVersionAtLeast`.

use std::{io, io::Write as _, process::Command};

fn main() -> io::Result<()> {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "macos" {
        return Ok(());
    }

    // ggml-metal.m uses `@available` checks; those need clang_rt when rustc links the final binary.
    // Cargo reads these linker directives from the build script's stdout.
    let mut cargo_output = io::stdout().lock();
    let Some(runtime_dir) = clang_runtime_dir() else {
        return writeln!(
            cargo_output,
            "cargo:warning=could not locate clang runtime dir; Metal Whisper may fail to link"
        );
    };
    writeln!(cargo_output, "cargo:rustc-link-search=native={runtime_dir}")?;
    writeln!(cargo_output, "cargo:rustc-link-lib=static=clang_rt.osx")
}

fn clang_runtime_dir() -> Option<String> {
    let output = Command::new("clang")
        .arg("--print-runtime-dir")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let path = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    if path.is_empty() { None } else { Some(path) }
}
