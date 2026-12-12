//! The default log filter must let every workspace crate's events through.

use std::error::Error;
use std::fs;
use std::path::Path;

use creso_core::LogLevel;
use tracing::callsite::{Callsite, Identifier};
use tracing::field::FieldSet;
use tracing::metadata::Kind;
use tracing::subscriber::Interest;
use tracing::{Level, Metadata, Subscriber};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::prelude::*;

/// Callsite for metadata built at runtime with a non-static target.
struct TestCallsite;

static TEST_CALLSITE: TestCallsite = TestCallsite;

static TEST_METADATA: Metadata<'static> = Metadata::new(
    "test event",
    "test",
    Level::ERROR,
    None,
    None,
    None,
    FieldSet::new(&[], Identifier(&TEST_CALLSITE)),
    Kind::EVENT,
);

impl Callsite for TestCallsite {
    fn set_interest(&self, _interest: Interest) {}

    fn metadata(&self) -> &Metadata<'_> {
        &TEST_METADATA
    }
}

/// Whether the default filter for `config_level` lets an event through.
fn passes(config_level: LogLevel, target: &str, level: Level) -> bool {
    let subscriber =
        tracing_subscriber::registry().with(EnvFilter::new(config_level.default_env_filter()));
    let metadata = Metadata::new(
        "test event",
        target,
        level,
        None,
        None,
        None,
        FieldSet::new(&[], Identifier(&TEST_CALLSITE)),
        Kind::EVENT,
    );
    subscriber.enabled(&metadata)
}

/// `tracing` targets of every package, library, and binary in `crates/*`.
fn workspace_targets() -> Result<Vec<String>, Box<dyn Error>> {
    let crates_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut targets = Vec::new();
    for entry in fs::read_dir(crates_dir)? {
        let manifest = entry?.path().join("Cargo.toml");
        let Ok(text) = fs::read_to_string(&manifest) else {
            continue;
        };
        let mut section = "";
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                section = line;
            } else if matches!(section, "[package]" | "[lib]" | "[[bin]]")
                && let Some(value) = line.strip_prefix("name")
                && let Some(name) = value.trim_start().strip_prefix('=')
            {
                targets.push(name.trim().trim_matches('"').replace('-', "_"));
            }
        }
    }
    Ok(targets)
}

#[test]
fn default_filter_covers_every_workspace_crate() -> Result<(), Box<dyn Error>> {
    let targets = workspace_targets()?;
    for expected in ["cresoedit", "creso_core", "creso_update", "creso_pilot"] {
        assert!(
            targets.iter().any(|target| target == expected),
            "{expected}"
        );
    }
    for target in &targets {
        let module = format!("{target}::module");
        for &config_level in LogLevel::ALL {
            for name in [target.as_str(), module.as_str()] {
                assert!(passes(config_level, name, Level::ERROR), "{name}");
            }
        }
        assert!(passes(LogLevel::Info, &module, Level::INFO), "{module}");
        assert!(!passes(LogLevel::Info, &module, Level::DEBUG), "{module}");
        assert!(passes(LogLevel::Trace, &module, Level::TRACE), "{module}");
    }
    Ok(())
}

#[test]
fn default_filter_passes_errors_from_late_added_crates() {
    for target in [
        "creso_update::install",
        "creso_remote::server",
        "creso_history::store",
        "creso_pilot::queue",
        "creso_github::gh",
    ] {
        assert!(passes(LogLevel::Info, target, Level::ERROR), "{target}");
        assert!(!passes(LogLevel::Error, target, Level::WARN), "{target}");
    }
}

#[test]
fn default_filter_keeps_other_crates_and_render_spans_off() {
    for target in ["gpui::window", "wgpu_core::device", "hyper::proto"] {
        assert!(!passes(LogLevel::Trace, target, Level::ERROR), "{target}");
    }
    // Render spans stay opt-in: they would otherwise fire on every view render.
    assert!(!passes(LogLevel::Trace, "creso_render", Level::TRACE));
    assert!(!passes(LogLevel::Info, "creso_render", Level::INFO));
}
