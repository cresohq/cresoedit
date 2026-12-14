//! One-time cleanup of the former Piper downloads.

use std::{fs, io, path::Path};

const VOICES: &[(&str, &str)] = &[
    ("de-thorsten-medium", "de_DE-thorsten-medium"),
    ("de-kerstin-medium", "de_DE-kerstin-medium"),
    ("en-lessac-medium", "en_US-lessac-medium"),
];

/// Remove only catalog files in the former per-voice directories.
///
/// # Errors
/// Returns filesystem errors so a failed cleanup can retry on the next launch.
pub fn remove_legacy_voices() -> io::Result<()> {
    if let Some(data) = dirs::data_dir() {
        clean(&data.join("cresoedit/tts-models"))?;
    }
    Ok(())
}

fn is_directory(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(meta.is_dir()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn clean(root: &Path) -> io::Result<()> {
    let marker = root.join(".piper-removed");
    if !is_directory(root)? || marker.try_exists()? {
        return Ok(());
    }
    for (id, name) in VOICES {
        let dir = root.join(id);
        if !is_directory(&dir)? {
            continue;
        }
        for suffix in [".onnx", ".onnx.json"] {
            let path = dir.join(format!("{name}{suffix}"));
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_file() => fs::remove_file(path)?,
                Ok(_) => (),
                Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                Err(error) => return Err(error),
            }
        }
    }
    fs::File::create_new(marker)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_only_catalog_pairs_once() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        for (id, name) in VOICES {
            let dir = root.join(id);
            fs::create_dir(&dir)?;
            for suffix in [".onnx", ".onnx.json", ".onnx.part"] {
                fs::write(dir.join(format!("{name}{suffix}")), [])?;
            }
            fs::write(dir.join("unknown.onnx"), [])?;
            fs::write(dir.join("ggml-tiny.bin"), [])?;
        }
        clean(root)?;
        for (id, name) in VOICES {
            let dir = root.join(id);
            assert!(!dir.join(format!("{name}.onnx")).try_exists()?);
            assert!(!dir.join(format!("{name}.onnx.json")).try_exists()?);
            assert!(dir.join(format!("{name}.onnx.part")).is_file());
            assert!(dir.join("unknown.onnx").is_file());
            assert!(dir.join("ggml-tiny.bin").is_file());
        }
        let restored = root.join("en-lessac-medium/en_US-lessac-medium.onnx");
        fs::write(&restored, [])?;
        clean(root)?;
        assert!(restored.is_file());
        Ok(())
    }
}
