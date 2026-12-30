//! Terminal lifecycle management and interactive TUI event loop.

pub(crate) mod app;
pub(crate) mod composer;
#[cfg(any(windows, test))]
mod console_keys;
mod glyphs;
mod input;
mod markdown;
mod overlays;
pub(crate) mod picker;
mod popup;
mod prompt_keys;
pub(crate) mod render;
mod suggest;
mod threads;
mod transcript;
mod wrap;

use std::io::{self, Write};
use std::sync::mpsc;
use std::time::Instant;

use creso_projects::ProjectFile;
use crossterm::event::{DisableBracketedPaste, EnableBracketedPaste, Event};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use self::app::{AppAction, TuiApp};
use self::input::Choices;
use crate::args::ChatOptions;
use crate::chat_settings::{ChatMode, FULL_AUTO_WARNING};
use crate::client::Link;
use crate::link::{self, LinkMessage};
use crate::opening::Opening;
use crate::permissions::SKIP_PERMISSIONS_WARNING;
use crate::switching::{available_profile_entries, available_provider_entries};

enum LoopMessage {
    Link(LinkMessage),
    Term(Event),
    /// The project's files for the `@` suggestions.
    Files(Vec<ProjectFile>),
    Signal,
    Tick,
}

/// RAII guard that restores the terminal when leaving the TUI.
struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let guard = Self;
        #[cfg(windows)]
        console_keys::report_size(true)?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen, EnableBracketedPaste)?;
        Ok(guard)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut stdout = io::stdout();
        let _ = execute!(stdout, DisableBracketedPaste, LeaveAlternateScreen);
        #[cfg(windows)]
        let _ = console_keys::report_size(false);
        let _ = disable_raw_mode();
        let _ = stdout.flush();
    }
}

/// Runs the full-screen `ratatui` TUI in the current terminal.
pub(crate) fn run_tui(chat: Opening, opts: &ChatOptions) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    threads::start(tx.clone()).map_err(|err| format!("failed to start the chat: {err}"))?;
    let guard = TerminalGuard::enter().map_err(|err| format!("failed to start TUI: {err}"))?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal =
        Terminal::new(backend).map_err(|err| format!("failed to initialize terminal: {err}"))?;

    let lacks_targets = chat.lacks_targets;
    let notice = chat.notice.clone();
    let link = tx.clone();
    let client = chat.start(move |attempt| {
        let tx = link.clone();
        link::connect(attempt, move |message| {
            tx.send(LoopMessage::Link(message)).is_ok()
        })
    });
    let mut app = TuiApp::new(client);
    app.model.clone_from(&opts.model);
    refresh_choices(&mut app);
    if let Some(notice) = notice {
        app.notice(notice);
    }
    if opts.mode == Some(ChatMode::FullAuto) {
        app.notice(String::from(FULL_AUTO_WARNING));
    }
    app.skip_permissions = opts.skip_permissions;
    if opts.skip_permissions {
        app.notice(String::from(SKIP_PERMISSIONS_WARNING));
    }
    if lacks_targets {
        app.notice(String::from(
            "No agent may be delegated to yet. Set this up with `cresocli config delegation`.",
        ));
    }
    run_loop(&rx, &tx, &mut terminal, &mut app);
    // The terminal is free again before the last messages are sent.
    drop(terminal);
    drop(guard);
    if let Some(reason) = app.failure {
        return Err(reason);
    }
    let words = app.client.finish(|limit| {
        let end = Instant::now() + limit;
        loop {
            match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(LoopMessage::Link(message)) => return Some(message),
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    });
    if let Some(words) = words {
        let _ = writeln!(io::stderr(), "{words}");
    }
    Ok(())
}

fn run_loop(
    rx: &mpsc::Receiver<LoopMessage>,
    tx: &mpsc::Sender<LoopMessage>,
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut TuiApp,
) {
    let mut is_outdated = true;
    loop {
        app.follow_chat();
        if app.failure.is_some() {
            return;
        }
        // More may have happened already: one frame shows all of it.
        let next = rx.try_recv();
        if next.is_err()
            && std::mem::take(&mut is_outdated)
            && let Err(err) = terminal.draw(|frame| render::render(frame, app))
        {
            app.failure = Some(format!("draw error: {err}"));
            return;
        }
        let Some(message) = next.ok().or_else(|| rx.recv().ok()) else {
            return;
        };
        let actions = match message {
            LoopMessage::Link(message) => {
                app.client.hear(message);
                Vec::new()
            }
            LoopMessage::Term(Event::Key(key)) => app.handle_key(key),
            LoopMessage::Term(Event::Paste(text)) => {
                app.handle_paste(&text);
                app.refresh_suggestions().into_iter().collect()
            }
            LoopMessage::Files(files) => {
                app.set_files(files);
                app.refresh_suggestions().into_iter().collect()
            }
            LoopMessage::Term(_) => Vec::new(),
            LoopMessage::Tick => {
                app.tick();
                // Nothing moves while nothing works.
                if !app.is_working() && *app.client.link() == Link::Up {
                    continue;
                }
                Vec::new()
            }
            LoopMessage::Signal => return,
        };
        is_outdated = true;
        for action in actions {
            match action {
                AppAction::OpenPicker(kind) => {
                    refresh_choices(app);
                    app.open_picker(kind);
                }
                AppAction::ReadFiles => {
                    let root = app.folder().to_path_buf();
                    threads::read_files(root, tx.clone())
                        .unwrap_or_else(|err| app.files_failed(&err));
                }
                AppAction::Quit => return,
            }
        }
    }
}

/// Looks up the providers and accounts the user can switch to.
fn refresh_choices(app: &mut TuiApp) {
    let provider = app.client.settings.provider();
    let profile = app.client.profile_label();
    app.choices = Choices {
        providers: available_provider_entries(&app.client.profiles, provider),
        profiles: available_profile_entries(&app.client.profiles, provider, profile),
    };
    app.suggest.outdated();
}

#[cfg(test)]
mod tests;
