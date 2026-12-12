//! Paths that are always skipped by project walks, even when `.gitignore` is disabled.
//!
//! Mirrors the heavy build/dependency roots VS Code effectively keeps out of the hot path
//! (`target/`, `node_modules/`, etc.) so "show ignored" stays snappy.

use std::ffi::OsStr;
use std::path::Path;

/// Returns `true` if this name is an internal atomic-save sibling (see `creso_core::atomic_write`).
///
/// These appear for a few milliseconds next to the real file and must never surface in the
/// Explorer, Quick Open index, or search — even when "show ignored" is on.
pub fn is_atomic_save_temp_name(name: &OsStr) -> bool {
    name.to_string_lossy()
        .contains(creso_core::ATOMIC_SAVE_TEMP_MARKER)
}

/// Returns `true` if a walk entry with this file name must never be indexed or searched.
pub fn is_always_skipped_entry_name(name: &OsStr) -> bool {
    if name == ".git" || name == ".DS_Store" {
        return true;
    }
    if is_atomic_save_temp_name(name) {
        return true;
    }
    is_always_skipped_dir_name(name)
}

/// Returns `true` if this directory basename is a well-known heavy build or dependency root.
pub fn is_always_skipped_dir_name(name: &OsStr) -> bool {
    matches!(
        name.to_str(),
        Some(
            "target"
                | "node_modules"
                | ".venv"
                | "venv"
                | "__pycache__"
                | "dist"
                | "build"
                | ".next"
                | ".nuxt"
                | ".turbo"
                | "Pods"
                | ".gradle"
        )
    )
}

/// Returns `true` if any path component is an always-skipped entry.
pub fn path_has_always_skipped_component(path: &Path) -> bool {
    path.components()
        .any(|component| is_always_skipped_entry_name(component.as_os_str()))
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::Path;

    use super::{
        is_always_skipped_dir_name, is_always_skipped_entry_name, is_atomic_save_temp_name,
        path_has_always_skipped_component,
    };

    #[test]
    fn skips_heavy_dirs_and_noise() {
        assert!(is_always_skipped_dir_name(OsStr::new("target")));
        assert!(is_always_skipped_dir_name(OsStr::new("node_modules")));
        assert!(is_always_skipped_dir_name(OsStr::new(".venv")));
        assert!(is_always_skipped_entry_name(OsStr::new(".git")));
        assert!(is_always_skipped_entry_name(OsStr::new(".DS_Store")));
        assert!(is_atomic_save_temp_name(OsStr::new(
            ".main.rs.creso-tmp-1-2"
        )));
        assert!(is_always_skipped_entry_name(OsStr::new(
            ".main.rs.creso-tmp-1-2"
        )));
        // Current temp files: the marker plus a short suffix, without the target's name.
        assert!(is_atomic_save_temp_name(OsStr::new(&format!(
            "{}{}",
            creso_core::ATOMIC_SAVE_TEMP_MARKER,
            "4711-1234567890"
        ))));
        assert!(is_always_skipped_entry_name(OsStr::new(
            ".creso-tmp-Ab3dEf"
        )));
        assert!(!is_atomic_save_temp_name(OsStr::new("main.rs")));
        assert!(!is_always_skipped_entry_name(OsStr::new("src")));
        assert!(!is_always_skipped_dir_name(OsStr::new("src")));
    }

    #[test]
    fn detects_skipped_components_in_paths() {
        assert!(path_has_always_skipped_component(Path::new(
            "/repo/target/debug/app"
        )));
        assert!(path_has_always_skipped_component(Path::new(
            "/repo/node_modules/pkg/a.js"
        )));
        assert!(!path_has_always_skipped_component(Path::new(
            "/repo/src/main.rs"
        )));
    }
}
