//! Resolve npm's Windows Codex launcher to the native app-server executable.
//! The .cmd file is only a marker. Never interpret a shim or use the project as PATH.
use std::path::{Path, PathBuf};

pub(super) fn in_dir(dir: &Path, file: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    resolve(&dir.join("codex.exe"), &file).or_else(|| resolve(&dir.join("codex.cmd"), file))
}

pub(super) fn resolve(path: &Path, file: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    if !path.is_absolute() || !file(path) {
        return None;
    }
    if path.extension()?.eq_ignore_ascii_case("exe") {
        return Some(path.to_owned());
    }
    if !path.file_name()?.eq_ignore_ascii_case("codex.cmd") {
        return None;
    }
    let package = match std::env::consts::ARCH {
        "x86_64" => "codex-win32-x64",
        "aarch64" => "codex-win32-arm64",
        _ => return None,
    };
    let modules = path.parent()?.join("node_modules/@openai");
    let codex = modules.join("codex");
    let target = format!("vendor/{}-pc-windows-msvc", std::env::consts::ARCH);
    [
        codex.join("node_modules/@openai").join(package),
        modules.join(package),
        codex,
    ]
    .into_iter()
    .flat_map(|base| {
        let vendor = base.join(&target);
        [vendor.join("bin/codex.exe"), vendor.join("codex/codex.exe")]
    })
    .find(|candidate| file(candidate))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn resolves_npm_without_running_the_shim() -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().join("npm & tools");
        let binary = dir.join("node_modules/@openai/codex/node_modules/@openai/codex-win32-x64/vendor/x86_64-pc-windows-msvc/bin/codex.exe");
        fs::create_dir_all(
            binary
                .parent()
                .ok_or_else(|| std::io::Error::other("missing parent"))?,
        )?;
        let shim = dir.join("codex.cmd");
        fs::write(&shim, "exit /b 1")?;
        fs::write(dir.join("codex"), "")?;
        assert_eq!(in_dir(&dir, Path::is_file), None);
        fs::write(&binary, "")?;
        assert_eq!(resolve(&shim, Path::is_file), Some(binary.clone()));
        assert_eq!(in_dir(&dir, Path::is_file), Some(binary));
        let standalone = dir.join("codex.exe");
        fs::write(&standalone, "")?;
        assert_eq!(in_dir(&dir, Path::is_file), Some(standalone));
        Ok(())
    }

    #[test]
    fn refuses_relative_paths_and_arbitrary_scripts() {
        for name in [
            "codex.exe",
            r".\codex.cmd",
            r"C:\tools\other.cmd",
            r"C:\tools\codex.bat",
            r"C:\tools\codex.ps1",
        ] {
            assert_eq!(resolve(Path::new(name), |_| true), None);
        }
    }
}
