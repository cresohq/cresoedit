//! Identifies empty directory mount points that Codex temporarily creates on the Linux host.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const SYNTHETIC_MARKER: &[u8] = b"synthetic\n";

pub(crate) fn is_protected_name(name: &OsStr) -> bool {
    matches!(name.to_str(), Some(".agents" | ".aws" | ".codex"))
}

pub(crate) fn hide_placeholder(path: &Path) -> bool {
    hide_placeholder_in(path, &std::env::temp_dir())
}

fn hide_placeholder_in(path: &Path, temp_dir: &Path) -> bool {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
        _ => return false,
    };
    let markers = marker_dir(path, temp_dir, metadata.uid());
    if !fs::read_dir(markers).is_ok_and(|mut entries| entries.any(is_live_synthetic_marker)) {
        return false;
    }
    match fs::read_dir(path) {
        Ok(mut entries) => entries.next().is_none(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

fn marker_dir(path: &Path, temp_dir: &Path, uid: u32) -> PathBuf {
    // Codex's Linux mount registry uses FNV-1a over the absolute path bytes.
    // https://github.com/openai/codex/blob/rust-v0.177.1/codex-rs/linux-sandbox/src/linux_run_main.rs
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &byte in path.as_os_str().as_encoded_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    temp_dir
        .join(format!("codex-bwrap-synthetic-mount-targets-{uid}"))
        .join(format!("{hash:016x}"))
}

fn is_live_synthetic_marker(entry: std::io::Result<fs::DirEntry>) -> bool {
    let Ok(entry) = entry else {
        return false;
    };
    let name = entry.file_name();
    let Some(pid) = name.to_str().and_then(|name| name.parse::<u32>().ok()) else {
        return false;
    };
    let path = entry.path();
    fs::symlink_metadata(&path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() == SYNTHETIC_MARKER.len() as u64)
        && Path::new("/proc").join(pid.to_string()).is_dir()
        && fs::read(path).is_ok_and(|contents| contents == SYNTHETIC_MARKER)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_only_empty_directories_registered_as_synthetic() -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let placeholder = temp.path().join(".agents");
        fs::create_dir(&placeholder)?;
        let uid = fs::symlink_metadata(&placeholder)?.uid();
        let markers = marker_dir(&placeholder, temp.path(), uid);
        fs::create_dir_all(&markers)?;
        let marker = markers.join(std::process::id().to_string());

        assert!(!hide_placeholder_in(&placeholder, temp.path()));
        fs::write(&marker, "existing\n")?;
        assert!(!hide_placeholder_in(&placeholder, temp.path()));
        fs::write(markers.join("4294967295"), SYNTHETIC_MARKER)?;
        assert!(!hide_placeholder_in(&placeholder, temp.path()));
        fs::write(&marker, SYNTHETIC_MARKER)?;
        assert!(hide_placeholder_in(&placeholder, temp.path()));

        fs::write(placeholder.join("instructions.md"), "project instructions")?;
        assert!(!hide_placeholder_in(&placeholder, temp.path()));
        Ok(())
    }
}
