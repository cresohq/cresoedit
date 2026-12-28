//! Terminal lifecycle management and interactive TUI event loop.

pub(crate) mod app;
pub(crate) mod render;

use std::io::{self, Write};
use std::sync::{Arc, mpsc};
use std::task::{Context, Poll, Wake, Waker};
use std::thread;
use std::time::Duration;

use async_signal::{Signal, Signals};
use creso_agents::{AgentEvent, AgentHub, SessionLaunchSpec};
use crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste, Event};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use futures_util::StreamExt as _;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use self::app::{AppAction, SessionMeta, TranscriptItem, TuiApp};

enum LoopMessage {
    Agent(Box<AgentEvent>),
    Term(Event),
    Signal,
    Tick,
}

/// RAII guard that restores the terminal when leaving the TUI.
struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen, EnableBracketedPaste)?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut stdout = io::stdout();
        let _ = execute!(stdout, DisableBracketedPaste, LeaveAlternateScreen);
        let _ = disable_raw_mode();
        let _ = stdout.flush();
    }
}

/// Runs the full-screen `ratatui` TUI in the current terminal.
pub(crate) fn run_tui(spec: SessionLaunchSpec, skip_permissions: bool) -> Result<(), String> {
    let meta = SessionMeta {
        provider: spec.provider,
        profile: spec
            .profile
            .as_ref()
            .map_or_else(|| String::from("default"), |p| p.label.clone()),
        model: spec
            .initial_model
            .clone()
            .unwrap_or_else(|| String::from("default")),
        cwd: spec.cwd.display().to_string(),
    };

    let mut hub =
        AgentHub::new().with_global_instructions(creso_core::paths::global_instructions_path());
    let local_id = hub.spawn_session(spec).map_err(|spawn_err| {
        format!(
            "failed to start {}: {spawn_err}",
            meta.provider.display_name()
        )
    })?;

    let guard = TerminalGuard::enter().map_err(|err| format!("failed to start TUI: {err}"))?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal =
        Terminal::new(backend).map_err(|err| format!("failed to initialize terminal: {err}"))?;

    let (tx, rx) = mpsc::channel();
    spawn_signal_listener(tx.clone());
    spawn_event_forwarder(&hub, tx.clone());
    spawn_term_reader(tx.clone());
    spawn_ticker(tx);

    let mut app = TuiApp::new(meta);
    app.skip_permissions = skip_permissions;
    if skip_permissions {
        app.items.push(TranscriptItem::Notice(String::from(
            crate::permissions::SKIP_PERMISSIONS_WARNING,
        )));
    }
    let mut user_quit = false;

    loop {
        if let Err(err) = terminal.draw(|frame| render::render(frame, &app)) {
            app.failure = Some(format!("draw error: {err}"));
            break;
        }
        let Ok(msg) = rx.recv() else {
            break;
        };
        let actions = match msg {
            LoopMessage::Agent(agent_event) => app.handle_agent_event(&agent_event),
            LoopMessage::Term(Event::Key(key)) => app.handle_key(key),
            LoopMessage::Term(Event::Paste(text)) => {
                app.handle_paste(&text);
                Vec::new()
            }
            LoopMessage::Term(_) => Vec::new(),
            LoopMessage::Tick => {
                app.tick();
                Vec::new()
            }
            LoopMessage::Signal => {
                user_quit = true;
                vec![AppAction::Quit]
            }
        };

        let should_quit = dispatch_actions(actions, &hub, local_id, &mut app);
        if should_quit || app.exited {
            user_quit |= should_quit;
            break;
        }
    }

    hub.shutdown_all();
    drop(terminal);
    drop(guard);

    if !user_quit && let Some(reason) = app.failure {
        return Err(reason);
    }
    Ok(())
}

fn dispatch_actions(
    actions: Vec<AppAction>,
    hub: &AgentHub,
    local_id: creso_agents::LocalSessionId,
    app: &mut TuiApp,
) -> bool {
    for action in actions {
        match action {
            AppAction::SendPrompt(prompt) => {
                if let Err(err) = hub.send_prompt(local_id, prompt, Vec::new()) {
                    app.items.push(app::TranscriptItem::Error(err.to_string()));
                }
            }
            AppAction::CancelTurn => {
                let _ = hub.cancel_turn(local_id);
            }
            AppAction::RespondPermission {
                request_id,
                option_id,
            } => {
                let _ = hub.respond_permission(local_id, request_id, option_id);
            }
            AppAction::RespondPlan {
                request_id,
                accepted,
            } => {
                let _ = hub.respond_plan(local_id, request_id, accepted, None);
            }
            AppAction::LeavePlanMode => {
                let _ =
                    hub.set_config_option(local_id, String::from("mode"), String::from("agent"));
            }
            AppAction::Quit => return true,
        }
    }
    false
}

fn spawn_event_forwarder(hub: &AgentHub, tx: mpsc::Sender<LoopMessage>) {
    let events = hub.event_receiver();
    let _ = thread::Builder::new()
        .name(String::from("creso-tui-events"))
        .spawn(move || {
            while let Ok(event) = events.recv_blocking() {
                if tx.send(LoopMessage::Agent(Box::new(event))).is_err() {
                    break;
                }
            }
        });
}

fn spawn_term_reader(tx: mpsc::Sender<LoopMessage>) {
    let _ = thread::Builder::new()
        .name(String::from("creso-tui-input"))
        .spawn(move || {
            while let Ok(event) = event::read() {
                if tx.send(LoopMessage::Term(event)).is_err() {
                    break;
                }
            }
        });
}

fn spawn_ticker(tx: mpsc::Sender<LoopMessage>) {
    let _ = thread::Builder::new()
        .name(String::from("creso-tui-tick"))
        .spawn(move || {
            loop {
                thread::sleep(Duration::from_millis(120));
                if tx.send(LoopMessage::Tick).is_err() {
                    break;
                }
            }
        });
}

fn spawn_signal_listener(tx: mpsc::Sender<LoopMessage>) {
    #[cfg(unix)]
    let watched = [Signal::Term, Signal::Int, Signal::Hup];
    #[cfg(not(unix))]
    let watched = [Signal::Int];

    let Ok(mut signals) = Signals::new(watched) else {
        return;
    };
    let _ = thread::Builder::new()
        .name(String::from("creso-tui-signals"))
        .spawn(move || {
            let waker = Waker::from(Arc::new(ThreadUnparker(thread::current())));
            let mut cx = Context::from_waker(&waker);
            loop {
                match signals.poll_next_unpin(&mut cx) {
                    Poll::Ready(Some(Ok(_))) => {
                        let _ = tx.send(LoopMessage::Signal);
                        break;
                    }
                    Poll::Ready(Some(Err(_)) | None) => break,
                    Poll::Pending => thread::park(),
                }
            }
        });
}

struct ThreadUnparker(thread::Thread);

impl Wake for ThreadUnparker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

#[cfg(test)]
mod tests;
