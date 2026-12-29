//! Binary entrypoint for CresoEdit.

mod cli;
mod logging;
#[cfg(debug_assertions)]
mod render_counts;

use std::io::{self, IsTerminal, Write};
use std::panic;
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::Result;
use creso_chats::manager::Parts;
use creso_core::{AppConfig, LogLevel, ensure_logs_dir, write_crash_report};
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

fn init_logging(config_level: LogLevel) -> Option<logging::writer::LogGuard> {
    let filter = resolve_env_filter(config_level);

    let stdout_layer = tracing_subscriber::fmt::layer()
        .with_writer(io::stderr)
        .with_ansi(io::stderr().is_terminal())
        .with_target(true);

    let file_layer_and_guard = match ensure_logs_dir() {
        Ok(dir) => match logging::open_log(&dir) {
            Ok((writer, guard)) => {
                let layer = tracing_subscriber::fmt::layer()
                    .with_writer(writer)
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

/// Prints help or version, or rejects an unknown option. `None` when the editor should start.
fn run_cli_command() -> Option<ExitCode> {
    let (text, code) = match cli::parse(std::env::args_os().skip(1)) {
        cli::Command::Run => return None,
        cli::Command::Help => (cli::help_text(), 0),
        cli::Command::Version => (cli::version_text(), 0),
        cli::Command::Unknown(option) => {
            let _ = io::stderr().write_all(cli::unknown_option_text(&option).as_bytes());
            return Some(ExitCode::from(2));
        }
    };
    let mut stdout = io::stdout().lock();
    let written = stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush());
    // A closed pipe (`cresoedit --help | head -1`) is not worth an error message.
    Some(ExitCode::from(if written.is_ok() { code } else { 1 }))
}

/// Runs the chats for all editors of this user. The editor that started this looks at the code.
fn run_chat_manager() -> ExitCode {
    install_panic_hook();
    let config = AppConfig::load_default_or_default().config;
    let _log_guard = init_logging(config.log_level);
    #[cfg(unix)]
    creso_ssh::place_sockets_with(creso_core::paths::socket_dir);
    let parts = Parts {
        release: creso_ui::release_unused_memory,
        icons: creso_ui::app_icon_bytes,
        asks: creso_ui::tell_agent_asks,
    };
    match creso_chats::manager::run(parts) {
        Ok(_) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!(%err, "The chat manager could not run");
            ExitCode::FAILURE
        }
    }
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
    // Started by this app to run the voice of a Live call: end it when the app is gone.
    if let Some(code) = creso_live::run_voice_guard_if_requested() {
        return Ok(ExitCode::from(code));
    }
    // Started by a Creso Pilot run as its checks gate: run the command once no other run checks.
    if let Some(code) = creso_pilot::gate::run_cli_if_requested() {
        return Ok(ExitCode::from(code));
    }
    // Started by an editor to run the chats of this user. Before any thread starts.
    if creso_manager::manager_requested() {
        return Ok(run_chat_manager());
    }
    // `--help`, `--version`, and unknown options answer before any config, logging, or window.
    if let Some(code) = run_cli_command() {
        return Ok(code);
    }
    // Install the panic hook first so a failure during setup still leaves a crash report.
    install_panic_hook();
    // Read once: the log level comes from it, and the UI starts with it.
    let loaded = AppConfig::load_default_or_default();
    let _log_guard = init_logging(loaded.config.log_level);
    creso_core::paths::log_debug_folders();
    #[cfg(unix)]
    creso_ssh::place_sockets_with(creso_core::paths::socket_dir);
    creso_ui::run(loaded)?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests;
