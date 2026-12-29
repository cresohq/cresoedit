//! Runs install, update, and sign-in commands in the background and streams their output.

use std::io;
use std::path::PathBuf;
use std::process::{Command, ExitStatus};
use std::thread;

use async_channel::{Receiver, Sender};

use super::{
    TaskCommand, build_cli_command, detect_cli, detect_cli_after_task, failed_probe_status,
    install_unavailable, login_input,
};
use crate::lossy_lines::lossy_lines;
use crate::{CliStatus, CliTaskEvent, ProviderId};

/// Runs `command`, or ends the task with the reason when the provider has none on this platform.
pub(super) fn spawn_command_or_explain(
    provider: ProviderId,
    command: Option<TaskCommand>,
    custom_override: Option<PathBuf>,
    labels: (&'static str, &'static str),
    tx: Sender<CliTaskEvent>,
) {
    if let Some(command) = command {
        let failed = tx.clone();
        let started = spawn_streaming_task(
            provider,
            command,
            Vec::new(),
            custom_override,
            labels,
            None,
            tx,
        );
        if let Err(err) = started {
            report_not_started(provider, labels.1, &err, &failed);
        }
        return;
    }
    let failed = tx.clone();
    let started = thread::Builder::new()
        .name(format!("creso-cli-{}", provider.as_str()))
        .spawn(move || {
            let _ = tx.send_blocking(CliTaskEvent::Finished {
                provider,
                success: false,
                status: detect_cli(provider, custom_override.as_deref()),
                message: install_unavailable(provider),
            });
        });
    if let Err(err) = started {
        report_not_started(provider, labels.1, &err, &failed);
    }
}

/// Runs `install`, CresoEdit's own installer for `provider`, in the background and reports how it
/// ended.
pub(super) fn spawn_standalone_install(
    provider: ProviderId,
    custom_override: Option<PathBuf>,
    labels: (&'static str, &'static str),
    tx: Sender<CliTaskEvent>,
    install: impl FnOnce(&Sender<CliTaskEvent>) -> Result<(), String> + Send + 'static,
) {
    let failed = tx.clone();
    let started = thread::Builder::new()
        .name(format!("creso-cli-{}-install", provider.as_str()))
        .spawn(move || {
            let (ok_prefix, err_prefix) = labels;
            let outcome = install(&tx);
            let status = detect_cli_after_task(provider, custom_override.as_deref());
            let finished = match outcome {
                Ok(()) => succeeded(provider, ok_prefix, status),
                Err(err) => {
                    let message = format!("{err_prefix}: {err}");
                    let _ = tx.send_blocking(CliTaskEvent::LogLine {
                        provider,
                        line: err,
                    });
                    CliTaskEvent::Finished {
                        provider,
                        success: false,
                        status,
                        message,
                    }
                }
            };
            let _ = tx.send_blocking(finished);
        });
    if let Err(err) = started {
        report_not_started(provider, labels.1, &err, &failed);
    }
}

/// The end of a task that worked: `<ok_prefix> <provider> (<version>)`.
fn succeeded(provider: ProviderId, ok_prefix: &str, status: CliStatus) -> CliTaskEvent {
    let ver = status
        .version
        .as_deref()
        .map_or_else(String::new, |v| format!(" ({v})"));
    CliTaskEvent::Finished {
        provider,
        success: true,
        status,
        message: format!("{ok_prefix} {}{ver}", provider.display_name()),
    }
}

/// Ends a task whose thread did not start. Called from the UI: neither blocks nor looks for the
/// program.
pub(super) fn report_not_started(
    provider: ProviderId,
    err_prefix: &str,
    err: &io::Error,
    tx: &Sender<CliTaskEvent>,
) {
    let message = format!("{err_prefix}: {err}");
    let _ = tx.try_send(CliTaskEvent::Finished {
        provider,
        success: false,
        status: failed_probe_status(provider),
        message,
    });
}

pub(super) fn spawn_streaming_task(
    provider: ProviderId,
    command: TaskCommand,
    env_overrides: Vec<(String, String)>,
    custom_override: Option<PathBuf>,
    labels: (&'static str, &'static str),
    input: Option<Receiver<String>>,
    tx: Sender<CliTaskEvent>,
) -> std::io::Result<()> {
    thread::Builder::new()
        .name(format!("creso-cli-{}", provider.as_str()))
        .spawn(move || {
            let (ok_prefix, err_prefix) = labels;
            let _ = tx.send_blocking(CliTaskEvent::LogLine {
                provider,
                line: format!("$ {}", command.display()),
            });

            let wait_result = run_attempts(provider, &command, &env_overrides, input.as_ref(), &tx);
            let status = detect_cli_after_task(provider, custom_override.as_deref());
            match wait_result {
                Ok(exit) if exit.success() => {
                    let _ = tx.send_blocking(succeeded(provider, ok_prefix, status));
                }
                Ok(exit) => {
                    let code = exit
                        .code()
                        .map_or_else(|| String::from("signal"), |c| format!("exit {c}"));
                    let _ = tx.send_blocking(CliTaskEvent::Finished {
                        provider,
                        success: false,
                        status,
                        message: format!("{err_prefix} ({code})"),
                    });
                }
                Err(err) => {
                    let _ = tx.send_blocking(CliTaskEvent::Finished {
                        provider,
                        success: false,
                        status,
                        message: format!("{err_prefix}: {err}"),
                    });
                }
            }
        })
        .map(|_| ())
}

/// Runs `command`'s processes until one succeeds and returns the result of the last one started.
fn run_attempts(
    provider: ProviderId,
    command: &TaskCommand,
    env_overrides: &[(String, String)],
    input: Option<&Receiver<String>>,
    tx: &Sender<CliTaskEvent>,
) -> io::Result<ExitStatus> {
    let mut result = Err(io::Error::other("nothing to run"));
    for (program, args) in command.processes() {
        let cmd = build_cli_command(&program, &args, input.is_some(), env_overrides);
        result = run_streaming(provider, cmd, input, tx);
        if result.as_ref().is_ok_and(ExitStatus::success) {
            break;
        }
    }
    result
}

/// Runs one process and sends its output lines to `tx` while it runs.
fn run_streaming(
    provider: ProviderId,
    mut cmd: Command,
    input: Option<&Receiver<String>>,
    tx: &Sender<CliTaskEvent>,
) -> io::Result<ExitStatus> {
    let mut child = crate::kept::spawn(&mut cmd)?;
    let stdout = child
        .stdout
        .take()
        .map(|pipe| forward_lines(provider, pipe, tx.clone()));
    let stderr = child
        .stderr
        .take()
        .map(|pipe| forward_lines(provider, pipe, tx.clone()));
    let result = match input {
        Some(input) => login_input::wait_for_login(&mut child, input),
        None => child.wait(),
    };
    for reader in [stdout, stderr].into_iter().flatten() {
        let _ = reader.join();
    }
    result
}

fn forward_lines(
    provider: ProviderId,
    pipe: impl io::Read + Send + 'static,
    tx: Sender<CliTaskEvent>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        for line in lossy_lines(pipe) {
            let _ = tx.send_blocking(CliTaskEvent::LogLine { provider, line });
        }
    })
}
