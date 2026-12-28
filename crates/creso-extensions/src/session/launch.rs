//! Starting a session process, its I/O threads and the handshake.

use std::collections::HashSet;
use std::io::{BufReader, Write as _};
use std::process::{ChildStdin, ChildStdout, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use creso_extension_api::session::{
    ExtensionMessage, HostMessage, MAX_CAPABILITIES, MAX_LINE, MAX_MESSAGE, valid_name,
    valid_progress,
};

use super::limits::{self, Limits, Verdict};
use super::pending::{Delivery, Outcome, Pending};
use super::prompts::{self, Progress, Prompt};
use super::result_line::{self, RawAnswer};
use super::{Notification, Session, SessionConfig, SessionEnd, Shared, State, reap};
use crate::ExtensionError;
use crate::addons::extension::compat::session::{self, SessionProtocol};
use crate::lines::{self, Line};
use crate::native_binary::NativeBinary;

/// stderr bytes kept for the debug log.
const STDERR_HEAD: usize = 4096;

/// A number no earlier session of this process had.
fn next_serial() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

type Handshake = Result<ExtensionMessage, ExtensionError>;

pub(super) fn launch(
    binary: &NativeBinary,
    environment: &crate::environment::Environment,
    config: &SessionConfig,
    settings: creso_extension_api::settings::Settings,
) -> Result<Session, ExtensionError> {
    let requested = requested_capabilities(config)?;
    let mut command = binary.command()?;
    environment.apply(&mut command);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = binary.spawn(&mut command)?;
    let process_id = child.id();
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (outbox, lines) = mpsc::sync_channel(config.queue.max(1));
    let shared = Arc::new(Shared {
        serial: next_serial(),
        state: Mutex::new(State {
            pending: Pending::new(config.max_pending),
            outbox: Some(outbox),
            ended: None,
            last_handle: 0,
            handles: HashSet::new(),
            watchers: std::collections::HashMap::new(),
            unsent: Vec::new(),
            protocol: SessionProtocol::default(),
            overflowed: false,
        }),
        child: Mutex::new(Some(child)),
        grace: config.close_grace,
        outcome: Arc::default(),
        sinks: super::sinks::Sinks::default(),
        prompts: Mutex::default(),
        log: binary.log_id().map(Arc::from),
    });
    let abort = |error: ExtensionError| {
        if let Some(child) = shared.end(SessionEnd::Violation("start failed"), false) {
            reap(child, config.close_grace, false);
        }
        error
    };
    let (Some(stdin), Some(stdout)) = (stdin, stdout) else {
        return Err(abort(ExtensionError::InvalidResponse));
    };
    if let Some(stderr) = stderr {
        let label = config.purpose.clone();
        let log = binary.log_id().map(str::to_owned);
        std::thread::Builder::new()
            .name("creso-session-stderr".into())
            .spawn(move || {
                if let Some(id) = log {
                    crate::logs::drain_stderr(&id, stderr);
                    return;
                }
                let head = lines::drain_keeping_head(stderr, STDERR_HEAD);
                if !head.is_empty() {
                    tracing::debug!(
                        target: "creso_extensions::session",
                        purpose = %label,
                        stderr = %String::from_utf8_lossy(&head),
                        "session extension wrote to stderr"
                    );
                }
            })
            .map_err(|error| abort(error.into()))?;
    }
    std::thread::Builder::new()
        .name("creso-session-stdin".into())
        .spawn(move || write_loop(stdin, &lines))
        .map_err(|error| abort(error.into()))?;
    let (handshake, ready) = mpsc::sync_channel(1);
    let reader = Arc::clone(&shared);
    std::thread::Builder::new()
        .name("creso-session-stdout".into())
        .spawn(move || read_loop(stdout, &reader, handshake))
        .map_err(|error| abort(error.into()))?;
    let host_version = config
        .api_version
        .min(creso_extension_api::session::VERSION);
    let hello = HostMessage::hello(
        host_version,
        config.purpose.clone(),
        requested.clone(),
        settings,
    );
    shared.state().send(&hello).map_err(&abort)?;
    let answer = match ready.recv_timeout(config.handshake_timeout) {
        Ok(answer) => answer,
        Err(RecvTimeoutError::Timeout) => Err(ExtensionError::Timeout),
        Err(RecvTimeoutError::Disconnected) => Err(ExtensionError::Stopped),
    };
    let (protocol, capabilities) = answer
        .and_then(|message| {
            accepted_capabilities(message, host_version, &requested, &config.required)
        })
        .map_err(&abort)?;
    shared.state().protocol = protocol;
    Ok(Session {
        shared,
        capabilities,
        process_id,
    })
}

/// Required capabilities followed by optional ones, validated and without duplicates.
fn requested_capabilities(config: &SessionConfig) -> Result<Vec<String>, ExtensionError> {
    let requested: Vec<String> = config
        .required
        .iter()
        .chain(&config.optional)
        .cloned()
        .collect();
    let unique: HashSet<&String> = requested.iter().collect();
    let valid = valid_name(&config.purpose)
        && requested.len() <= MAX_CAPABILITIES
        && unique.len() == requested.len()
        && requested.iter().all(|name| valid_name(name));
    if !valid {
        return Err(ExtensionError::Provider(
            "Invalid extension session configuration".into(),
        ));
    }
    Ok(requested)
}

/// Checks the handshake answer and returns the negotiated wire shape and capabilities.
pub(super) fn accepted_capabilities(
    message: ExtensionMessage,
    host_version: u32,
    requested: &[String],
    required: &[String],
) -> Result<(SessionProtocol, Vec<String>), ExtensionError> {
    let ExtensionMessage::Ready {
        api_version,
        capabilities,
    } = message
    else {
        return Err(ExtensionError::InvalidResponse);
    };
    let protocol = session::accept(host_version, api_version)?;
    let unique: HashSet<&String> = capabilities.iter().collect();
    if unique.len() != capabilities.len()
        || !capabilities.iter().all(|name| requested.contains(name))
    {
        return Err(ExtensionError::InvalidResponse);
    }
    if let Some(missing) = required.iter().find(|name| !capabilities.contains(name)) {
        return Err(ExtensionError::Incompatible(format!(
            "The extension does not support “{missing}”. Update the extension"
        )));
    }
    Ok((protocol, capabilities))
}

fn write_loop(mut stdin: ChildStdin, lines: &Receiver<Vec<u8>>) {
    // Ends when the session drops its sender (stdin closes) or the process stops reading.
    for line in lines {
        if stdin.write_all(&line).and_then(|()| stdin.flush()).is_err() {
            return;
        }
    }
}

fn read_loop(stdout: ChildStdout, shared: &Shared, handshake: SyncSender<Handshake>) {
    let mut reader = BufReader::new(stdout);
    let mut handshake = Some(handshake);
    let mut protocol = SessionProtocol::default();
    let mut limits = Limits::default();
    let end = loop {
        let line = match lines::read_line(&mut reader, MAX_LINE) {
            Ok(Some(Line::Complete(line))) => line,
            Ok(Some(Line::TooLong)) => break SessionEnd::Violation(limits::REPLY_TOO_LARGE),
            Ok(None) | Err(_) => break SessionEnd::Exited(shared.exit_status()),
        };
        if handshake.is_none()
            && protocol.raw_results()
            && let Some((id, value)) = result_line::parse(&line)
        {
            match deliver_result(shared, id, value, line.len(), &mut limits) {
                Ok(()) => continue,
                Err(reason) => break SessionEnd::Violation(reason),
            }
        }
        let message = match serde_json::from_slice::<ExtensionMessage>(&line) {
            Ok(message) => message,
            Err(error) => {
                if let Some(id) = &shared.log {
                    let text = format!("Unreadable message: {error}");
                    crate::logs::record(id, crate::logs::LogKind::Error, &text);
                }
                break SessionEnd::Violation("invalid message");
            }
        };
        if let Some(handshake) = handshake.take() {
            let ready = matches!(message, ExtensionMessage::Ready { .. });
            if let ExtensionMessage::Ready { api_version, .. } = &message {
                protocol = SessionProtocol::negotiate(*api_version).unwrap_or(protocol);
            }
            let _ = handshake.send(Ok(message));
            if ready {
                continue;
            }
            break SessionEnd::Violation("expected ready");
        }
        if let Err(reason) = deliver(shared, protocol.extension(message), line.len(), &mut limits) {
            break SessionEnd::Violation(reason);
        }
    };
    if let Some(handshake) = handshake {
        let _ = handshake.send(Err(end.error()));
    }
    if let Some(child) = shared.end(end, false) {
        reap(child, shared.grace, false);
    }
}

fn deliver(
    shared: &Shared,
    message: ExtensionMessage,
    size: usize,
    limits: &mut Limits,
) -> Result<(), &'static str> {
    let (id, outcome) = match message {
        ExtensionMessage::Ready { .. } => return Err("unexpected ready"),
        ExtensionMessage::Result { id, value } => {
            let value = result_line::encode(&value).map_err(|_| "invalid message")?;
            return deliver_result(shared, id, value, size, limits);
        }
        ExtensionMessage::Error { id, message } => {
            if message.len() > MAX_MESSAGE {
                return Err("invalid error message");
            }
            let message = if message.trim().is_empty() {
                "The extension reported an error".to_owned()
            } else {
                message
            };
            (id, Err(ExtensionError::Provider(message)))
        }
        ExtensionMessage::Cancelled { id } => (id, Err(ExtensionError::Cancelled)),
        ExtensionMessage::Refresh { view } => {
            if !valid_name(&view) {
                return Err("invalid refresh request");
            }
            let (verdict, text) = limits.refresh(Instant::now());
            if let Some(text) = text {
                shared.record(&text);
            }
            match verdict {
                Verdict::Allow => shared.sinks.refresh(&view),
                Verdict::Drop => {}
                Verdict::Stop => return Err(limits::REFRESH_FLOOD),
            }
            return Ok(());
        }
        ExtensionMessage::Notify {
            method,
            handle,
            revision,
            params,
        } => {
            if !valid_name(&method) {
                return Err("invalid notification");
            }
            let (verdict, text) = limits.notification(size, Instant::now());
            if let Some(text) = text {
                shared.record(&text);
            }
            match verdict {
                Verdict::Allow => shared.sinks.notify(Notification {
                    session: shared.serial,
                    method,
                    handle,
                    revision,
                    params,
                }),
                Verdict::Drop => {}
                Verdict::Stop => return Err(limits::NOTIFY_FLOOD),
            }
            return Ok(());
        }
        ExtensionMessage::Dialog { .. } | ExtensionMessage::Progress { .. }
            if !admit_effect(shared, limits)? =>
        {
            return Ok(());
        }
        ExtensionMessage::Dialog { dialog, handle } => {
            // One wrong dialog is dropped; it does not end the session.
            match dialog.validate() {
                Ok(()) => prompt(shared, Prompt::Dialog { dialog, handle }),
                Err(error) => tracing::warn!(
                    target: "creso_extensions::session",
                    %error,
                    "session extension showed an invalid dialog"
                ),
            }
            return Ok(());
        }
        ExtensionMessage::Progress {
            id,
            title,
            percent,
            cancellable,
        } => {
            if !valid_progress(&title, percent) {
                return Err("invalid progress");
            }
            let progress = Progress {
                request: id,
                title,
                percent,
                cancellable,
            };
            prompt(shared, Prompt::Progress(progress));
            return Ok(());
        }
        _ => return Err("unsupported message"),
    };
    complete(shared, id, outcome)
}

/// Hands a successful answer of `size` bytes on the wire to its caller.
fn deliver_result(
    shared: &Shared,
    id: u64,
    value: RawAnswer,
    size: usize,
    limits: &mut Limits,
) -> Result<(), &'static str> {
    if size > shared.state().pending.limit(id) {
        if let Some(text) = limits.oversized_reply(Instant::now()) {
            shared.record(&text);
        }
        let refused = "The extension's reply is larger than the limit".into();
        return complete(shared, id, Err(ExtensionError::Provider(refused)));
    }
    complete(shared, id, Ok(value))
}

fn complete(shared: &Shared, id: u64, outcome: Outcome) -> Result<(), &'static str> {
    let delivery = shared.state().pending.complete(id, outcome);
    match delivery {
        Delivery::Delivered | Delivery::Late => {
            prompt(shared, Prompt::Done { request: id });
            Ok(())
        }
        Delivery::Unknown => Err("answer for an unknown request"),
    }
}

/// Whether a dialog or progress update is within the rate. Errors when the extension floods.
fn admit_effect(shared: &Shared, limits: &mut Limits) -> Result<bool, &'static str> {
    let (verdict, text) = limits.effect(Instant::now());
    if let Some(text) = text {
        shared.record(&text);
    }
    match verdict {
        Verdict::Allow => Ok(true),
        Verdict::Drop => Ok(false),
        Verdict::Stop => Err(limits::EFFECT_FLOOD),
    }
}

/// Shows `prompt` when the session's rules allow it. Takes the state lock before the prompt
/// lock, like [`Shared::end`] and [`super::PendingCall`].
fn prompt(shared: &Shared, prompt: Prompt) {
    // The sink only queues, so it runs under both locks: a prompt either reaches it before the
    // session's `Ended` or not at all.
    let state = shared.state();
    if state.ended.is_some() {
        return;
    }
    let mut prompts = shared.prompts();
    prompts::show(prompts.accept(prompt, |id| state.pending.is_waiting(id), Instant::now()));
}
