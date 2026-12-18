//! Binary entrypoint for CresoEdit.

mod logging;
#[cfg(debug_assertions)]
mod render_counts;

use std::io::{self, IsTerminal, Write};
use std::panic;
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::Result;
use creso_core::{AppConfig, LogLevel, ensure_logs_dir, write_crash_report};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::prelude::*;

fn resolve_env_filter(config_level: LogLevel) -> EnvFilter {
    // Prefer CRESO_LOG, then RUST_LOG, then the persisted settings value.
    if let Ok(raw) = std::env::var("CRESO_LOG")
        && let Ok(filter) = EnvFilter::try_new(&raw)
    {
        return filter;
    }
    if let Ok(filter) = EnvFilter::try_from_default_env() {
        return filter;
    }
    EnvFilter::new(config_level.default_env_filter())
}

fn init_logging(config_level: LogLevel) -> Option<WorkerGuard> {
    let filter = resolve_env_filter(config_level);

    let stdout_layer = tracing_subscriber::fmt::layer()
        .with_writer(io::stderr)
        .with_ansi(io::stderr().is_terminal())
        .with_target(true);

    let file_layer_and_guard = match ensure_logs_dir() {
        Ok(dir) => match logging::build_file_appender(&dir) {
            Ok(appender) => {
                let (non_blocking, guard) = tracing_appender::non_blocking(appender);
                let layer = tracing_subscriber::fmt::layer()
                    .with_writer(non_blocking)
                    .with_ansi(false)
                    .with_target(true);
                Some((layer, guard))
            }
            Err(err) => {
                let _ = writeln!(
                    io::stderr(),
                    "cresoedit: could not open log file in {}: {err}",
                    dir.display()
                );
                None
            }
        },
        Err(err) => {
            let _ = writeln!(
                io::stderr(),
                "cresoedit: could not create logs directory: {err}"
            );
            None
        }
    };

    let registry = tracing_subscriber::registry()
        .with(filter)
        .with(stdout_layer);
    #[cfg(debug_assertions)]
    let registry = registry.with(render_counts::RenderCounts::default());
    if let Some((file_layer, guard)) = file_layer_and_guard {
        registry.with(file_layer).init();
        Some(guard)
    } else {
        registry.init();
        None
    }
}

fn install_panic_hook() {
    let previous = Arc::new(panic::take_hook());
    panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map_or_else(|| String::from("<unknown>"), ToString::to_string);
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| String::from("Box<dyn Any>"));
        let body = format!("location={location}\n{payload}");
        write_crash_report(&body);
        previous(info);
    }));
}

fn main() -> Result<ExitCode> {
    // Started by `ssh` as its askpass program: forward the prompt to the window and exit.
    if let Some(code) = creso_ssh::askpass::run_client_from_env() {
        return Ok(ExitCode::from(code));
    }
    // Started by an agent CLI as `cresoedit --mcp`: serve stdio MCP over the local socket.
    if let Some(code) = creso_agents::creso_mcp::run_cli_if_requested() {
        return Ok(ExitCode::from(code));
    }
    // Started by a Creso Pilot run as its checks gate: run the command once no other run checks.
    if let Some(code) = creso_pilot::gate::run_cli_if_requested() {
        return Ok(ExitCode::from(code));
    }
    // Install the panic hook first so a failure during setup still leaves a crash report.
    install_panic_hook();
    // Read once: the log level comes from it, and the UI starts with it.
    let loaded = AppConfig::load_default_or_default();
    let _log_guard = init_logging(loaded.config.log_level);
    creso_ui::run(loaded)?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests;
