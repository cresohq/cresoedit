//! Headless CLI binary (`cresocli`) for CresoEdit agent sessions.

mod args;
mod chat_settings;
mod client;
mod commands;
mod config;
mod events;
mod link;
mod manager;
mod opening;
mod permissions;
mod place;
mod prompts;
mod providers;
mod remote;
mod sanitize;
mod session;
mod signals;
mod switching;
mod tui;
mod updates;
mod wording;

use std::ffi::OsString;
use std::io::{self, BufRead, IsTerminal, Write};
use std::process::ExitCode;

use args::{CliAction, help_text, parse_args, version_text};
use creso_agents::AgentProfilesConfig;

fn main() -> ExitCode {
    // Asked by `ssh` on behalf of the chat manager.
    #[cfg(unix)]
    if let Some(code) = creso_ssh::askpass::run_client_from_env() {
        return ExitCode::from(code);
    }
    if let Some(code) = creso_agents::creso_mcp::run_cli_if_requested() {
        return ExitCode::from(code);
    }
    if let Some(code) = manager::run_if_requested() {
        return code;
    }
    let stdout = io::stdout();
    let stderr = io::stderr();
    let mut out = stdout.lock();
    let mut err = stderr.lock();
    let input = io::BufReader::new(io::stdin());
    let args = std::env::args_os().skip(1);
    run(args, input, &mut out, &mut err)
}

fn run<I, S, R>(args: I, stdin: R, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
    R: BufRead + Send + 'static,
{
    let action = match parse_args(args) {
        Ok(action) => action,
        Err(parse_err) => {
            let _ = writeln!(err, "error: {parse_err}");
            let _ = writeln!(err, "Run `cresocli --help` for usage.");
            return ExitCode::FAILURE;
        }
    };

    // Fast path: exit immediately with zero agent discovery, network calls, or model loading.
    match action {
        CliAction::Help => write_or_fail(out, err, &help_text()),
        CliAction::Version => write_or_fail(out, err, &version_text()),
        CliAction::ListProviders => {
            let profiles = AgentProfilesConfig::load_read_only_default();
            match providers::list_providers(&profiles, out) {
                Ok(()) => ExitCode::SUCCESS,
                Err(io_err) => {
                    let _ = writeln!(err, "error: failed to write output: {io_err}");
                    ExitCode::FAILURE
                }
            }
        }
        CliAction::Update => updates::run_update(out, err),
        CliAction::Config(command) => config::run(command, out, err),
        CliAction::Remote(command) => remote::run(&command, out, err),
        CliAction::Chat(opts) => {
            let cwd = match std::env::current_dir() {
                Ok(dir) => dir,
                Err(io_err) => {
                    let _ = writeln!(
                        err,
                        "error: failed to determine current directory: {io_err}"
                    );
                    return ExitCode::FAILURE;
                }
            };
            let profiles = AgentProfilesConfig::load_read_only_default();
            let chat = match opening::open(&opts, profiles, &cwd) {
                Ok(chat) => chat,
                Err(msg) => {
                    let _ = writeln!(err, "error: {}", wording::for_terminal(&msg));
                    return ExitCode::FAILURE;
                }
            };
            let updates = updates::UpdateCheck::start();
            if let Some(notice) = updates.known() {
                let _ = writeln!(err, "{notice}");
            }
            let use_tui = !opts.plain && io::stdout().is_terminal() && io::stdin().is_terminal();
            let result = if use_tui {
                tui::run_tui(chat, &opts)
            } else {
                session::run_chat(chat.without_suggestions(), stdin, out, err, &opts)
            };
            if let Some(notice) = updates.found_meanwhile() {
                let _ = writeln!(err, "{notice}");
            }
            match result {
                Ok(()) => ExitCode::SUCCESS,
                Err(msg) => {
                    let _ = writeln!(err, "error: {}", wording::for_terminal(&msg));
                    ExitCode::FAILURE
                }
            }
        }
    }
}

fn write_or_fail(out: &mut dyn Write, err: &mut dyn Write, text: &str) -> ExitCode {
    if let Err(io_err) = writeln!(out, "{text}") {
        let _ = writeln!(err, "error: failed to write output: {io_err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::process::ExitCode;

    use super::run;

    #[test]
    fn help_fast_path_writes_usage_and_succeeds() {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run(["--help"], Cursor::new(""), &mut out, &mut err);
        assert_eq!(code, ExitCode::SUCCESS);
        let text = String::from_utf8_lossy(&out);
        assert!(text.contains("Usage: cresocli"));
        assert!(text.contains("--list-providers"));
        assert_eq!(err, [] as [u8; 0]);
    }

    #[test]
    fn version_fast_path_writes_version_and_succeeds() {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run(["-V"], Cursor::new(""), &mut out, &mut err);
        assert_eq!(code, ExitCode::SUCCESS);
        let text = String::from_utf8_lossy(&out);
        assert!(text.contains("cresocli "));
        assert!(text.contains(creso_core::APP_VERSION));
        assert_eq!(err, [] as [u8; 0]);
    }

    #[test]
    fn invalid_flag_writes_error_and_fails() {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run(["--unknown"], Cursor::new(""), &mut out, &mut err);
        assert_eq!(code, ExitCode::FAILURE);
        assert_eq!(out, [] as [u8; 0]);
        assert!(String::from_utf8_lossy(&err).contains("unknown flag"));
    }
}
