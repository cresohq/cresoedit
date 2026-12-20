//! Gives the Windows `cresoedit.exe` its icon and version information (Explorer, taskbar, file
//! properties). The application manifest comes from GPUI (`gpui-fast-windows`). Builds for other
//! systems do nothing here.

use std::error::Error;
use std::io::{self, Write as _};

fn main() -> Result<(), Box<dyn Error>> {
    // Cargo reads its directives from the build script's stdout.
    let mut out = io::stdout().lock();
    writeln!(out, "cargo::rerun-if-changed=build.rs")?;
    writeln!(
        out,
        "cargo::rerun-if-changed=../../packaging/windows/cresoedit.ico"
    )?;
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows::embed_resources()?;
    }
    Ok(())
}

#[cfg(windows)]
mod windows {
    use std::env;
    use std::error::Error;
    use std::path::{Path, PathBuf};

    /// Writes the resource script into `OUT_DIR` and links it into the binary. A failure stops
    /// the build: a Windows build without its icon would ship unnoticed.
    pub(super) fn embed_resources() -> Result<(), Box<dyn Error>> {
        let manifest_dir = env::var_os("CARGO_MANIFEST_DIR").ok_or("CARGO_MANIFEST_DIR unset")?;
        let out_dir = env::var_os("OUT_DIR").ok_or("OUT_DIR unset")?;
        let icon = Path::new(&manifest_dir).join("../../packaging/windows/cresoedit.ico");
        let script = PathBuf::from(out_dir).join("cresoedit.rc");
        std::fs::write(&script, resource_script(&icon))?;
        embed_resource::compile_for(&script, ["cresoedit"], embed_resource::NONE)
            .manifest_optional()
            .map_err(|err| format!("cannot compile the Windows resources: {err}").into())
    }

    /// Icon 1 is the one GPUI loads for its windows. `VERSIONINFO` uses the crate version.
    fn resource_script(icon: &Path) -> String {
        let version = env!("CARGO_PKG_VERSION");
        let numeric = [
            env!("CARGO_PKG_VERSION_MAJOR"),
            env!("CARGO_PKG_VERSION_MINOR"),
            env!("CARGO_PKG_VERSION_PATCH"),
            "0",
        ]
        .join(",");
        // The resource compiler reads backslashes as escapes.
        let icon = icon.display().to_string().replace('\\', "/");
        format!(
            r#"1 ICON "{icon}"

1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEFLAGSMASK 0x3f
FILEFLAGS 0x0
FILEOS 0x40004
FILETYPE 0x1
FILESUBTYPE 0x0
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "CresoHQ"
            VALUE "FileDescription", "CresoEdit"
            VALUE "FileVersion", "{version}"
            VALUE "InternalName", "cresoedit"
            VALUE "LegalCopyright", "Copyright 2026 CresoHQ and contributors. GPL-3.0-or-later."
            VALUE "OriginalFilename", "cresoedit.exe"
            VALUE "ProductName", "CresoEdit"
            VALUE "ProductVersion", "{version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 1200
    END
END
"#
        )
    }
}

#[cfg(not(windows))]
mod windows {
    use std::error::Error;

    /// Cross builds for Windows from another system have no resource compiler here.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "same signature as the Windows version, which can fail"
    )]
    pub(super) const fn embed_resources() -> Result<(), Box<dyn Error>> {
        Ok(())
    }
}
