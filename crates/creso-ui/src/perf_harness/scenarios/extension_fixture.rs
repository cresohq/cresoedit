//! Real SDK processes in the harness's temporary add-on store, shared by the extension scenarios.
use std::path::PathBuf;
use std::time::{Duration, Instant};

use creso_extensions::addons::AddonStore;
use creso_kit::TestAppContext;

use super::super::fixture::sandbox_home;

/// An extension a scenario installs as a development folder.
#[derive(Clone, Copy)]
pub(super) enum Extension {
    /// The SDK `csv_table` example: a grid that shares its text with the text editor.
    CsvTable,
    /// The SDK `env_editor` example: a grid that owns its file.
    #[cfg(not(target_os = "linux"))]
    EnvEditor,
    /// The SDK `perf_status` example: a status view that counts its refreshes.
    Status,
    /// The SDK `byte_editor` example, for binary files.
    #[cfg(not(target_os = "linux"))]
    ByteEditor,
    /// The SDK `todo_lint` example: definitions, references, and rename on words.
    #[cfg(not(target_os = "linux"))]
    Navigation,
    /// The SDK `text_tools` example: commands on the selection and the whole document.
    TextTools,
    /// The SDK `data_browser` example: a million-row panel with detail and form.
    Panel,
}

impl Extension {
    /// The built binary below `CRESO_PERF_BIN` and the manifest.
    const fn parts(self) -> (&'static str, &'static str) {
        match self {
            Self::CsvTable => (
                "examples/csv_table",
                include_str!(
                    "../../../../../crates/creso-extension-api/examples/csv_table/extension.toml"
                ),
            ),
            #[cfg(not(target_os = "linux"))]
            Self::EnvEditor => (
                "examples/env_editor",
                include_str!(
                    "../../../../../crates/creso-extension-api/examples/env_editor/extension.toml"
                ),
            ),
            Self::Status => (
                "examples/perf_status",
                r#"id = "test.status"
name = "Render Counter"
description = "Counts refresh requests"
version = "1.0.0"
api_version = 1
kind = "extension"
platform = "linux-x86_64"
[[views]]
id = "count"
title = "Count"
kind = "status"
[capabilities]
"#,
            ),
            #[cfg(not(target_os = "linux"))]
            Self::ByteEditor => (
                "examples/byte_editor",
                include_str!(
                    "../../../../../crates/creso-extension-api/examples/byte_editor/extension.toml"
                ),
            ),
            #[cfg(not(target_os = "linux"))]
            Self::Navigation => (
                "examples/todo_lint",
                include_str!(
                    "../../../../../crates/creso-extension-api/examples/todo_lint/extension.toml"
                ),
            ),
            Self::TextTools => (
                "examples/text_tools",
                include_str!(
                    "../../../../../crates/creso-extension-api/examples/text_tools/extension.toml"
                ),
            ),
            Self::Panel => (
                "examples/data_browser",
                include_str!(
                    "../../../../../crates/creso-extension-api/examples/data_browser/extension.toml"
                ),
            ),
        }
    }
}

/// Development folders that are removed again on drop.
pub(super) struct Fixture(Vec<tempfile::TempDir>);

impl Fixture {
    #[expect(
        clippy::unwrap_used,
        clippy::disallowed_methods,
        reason = "synchronous test setup before GPUI boots"
    )]
    pub(super) fn install(extensions: &[Extension]) -> Self {
        let mut folders = Vec::new();
        for extension in extensions {
            let dir = tempfile::tempdir_in(sandbox_home().canonicalize().unwrap()).unwrap();
            let (binary, manifest) = extension.parts();
            let binary = format!("{binary}{}", std::env::consts::EXE_SUFFIX);
            let fixture = format!("fixture{}", std::env::consts::EXE_SUFFIX);
            let path = PathBuf::from(std::env::var_os("CRESO_PERF_BIN").unwrap()).join(binary);
            std::fs::copy(path, dir.path().join(&fixture)).unwrap();
            std::fs::write(
                dir.path().join("extension.toml"),
                format!("dev_binary = \"{fixture}\"\n{manifest}"),
            )
            .unwrap();
            AddonStore::for_user()
                .unwrap()
                .add_development_folder(dir.path())
                .unwrap();
            folders.push(dir);
        }
        Self(folders)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for folder in &self.0 {
            assert!(
                AddonStore::for_user()
                    .and_then(|store| store.remove_development_folder(folder.path()))
                    .is_ok()
            );
        }
    }
}

/// Drains GPUI until `ready` holds; fails after eight seconds.
pub(super) fn wait(cx: &TestAppContext, what: &str, ready: impl Fn() -> bool) {
    let start = Instant::now();
    loop {
        cx.run_until_parked();
        if ready() {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "timeout waiting for {what}"
        );
        std::thread::yield_now();
    }
}
