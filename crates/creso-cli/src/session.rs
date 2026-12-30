//! A chat as plain text: every line that is typed or piped in is a message, a command, or the
//! answer to an open request.

use std::io::{self, BufRead, Write};
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use crate::args::ChatOptions;
use crate::chat_settings::{ChatMode, FULL_AUTO_WARNING, mode_values};
use crate::client::{Client, Event, Link};
use crate::commands::{CommandId, Input, classify};
use crate::events::Printer;
use crate::link::{self, LinkMessage};
use crate::opening::Opening;
use crate::permissions::{SKIP_PERMISSIONS_WARNING, parse_permission_choice, reply_option_id};
use crate::prompts::PendingPrompt;
use crate::sanitize::{sanitize_line, sanitize_multiline};
use crate::signals;
use crate::wording;

enum LoopMessage {
    Link(LinkMessage),
    Input(String),
    /// Why typed input could not be read.
    Unreadable(String),
    Signal,
    Eof,
}

/// What follows from something that happened.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Next {
    GoOn,
    /// The input ended, and everything it asked for is done.
    Done,
    /// The user leaves. The agent goes on.
    Leave,
    Fail(String),
}

/// A chat as plain text.
struct Plain<'a> {
    client: Client,
    printer: Printer,
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
    /// No more input comes.
    is_over: bool,
    has_sent: bool,
    last_error: Option<String>,
    unsent: bool,
    /// What an older version still works on, as it was shown last.
    waits_for: Option<String>,
}

/// Shows the chat until the input ends and the agent is done with it, or the user leaves.
pub(crate) fn run_chat<R>(
    chat: Opening,
    stdin: R,
    out: &mut dyn Write,
    err: &mut dyn Write,
    opts: &ChatOptions,
) -> Result<(), String>
where
    R: BufRead + Send + 'static,
{
    let model = opts.model.as_deref();
    let model = model.map_or_default(|model| format!(" (model: {model})"));
    let _ = writeln!(
        out,
        "{}{model}. Commands: /mode, /effort, /cancel, /quit",
        chat.title()
    );
    let _ = out.flush();
    if let Some(notice) = &chat.notice {
        let _ = writeln!(err, "{notice}");
    }
    if opts.skip_permissions {
        let _ = writeln!(err, "{SKIP_PERMISSIONS_WARNING}");
    }
    if opts.mode == Some(ChatMode::FullAuto) {
        let _ = writeln!(err, "{FULL_AUTO_WARNING}");
    }
    let _ = err.flush();

    let (tx, rx) = mpsc::channel();
    let signal = tx.clone();
    signals::listen(move || {
        let _ = signal.send(LoopMessage::Signal);
    })
    .and_then(|()| spawn_stdin_reader(stdin, tx.clone()))
    .map_err(|err| format!("failed to start the chat: {err}"))?;
    let client = chat.start(move |attempt| {
        let tx = tx.clone();
        link::connect(attempt, move |message| {
            tx.send(LoopMessage::Link(message)).is_ok()
        })
    });
    let mut plain = Plain::new(client, out, err);
    let next = plain.run(&rx);
    plain.finish(next, &rx)
}

impl<'a> Plain<'a> {
    fn new(client: Client, out: &'a mut dyn Write, err: &'a mut dyn Write) -> Self {
        Self {
            client,
            printer: Printer::default(),
            out,
            err,
            is_over: false,
            has_sent: false,
            last_error: None,
            unsent: false,
            waits_for: None,
        }
    }

    fn run(&mut self, messages: &mpsc::Receiver<LoopMessage>) -> Next {
        loop {
            // What happened while the chat was started comes first.
            let next = self.follow();
            if next != Next::GoOn {
                return next;
            }
            let Ok(message) = messages.recv() else {
                return Next::Leave;
            };
            match message {
                LoopMessage::Link(message) => self.client.hear(message),
                LoopMessage::Input(line) => {
                    if self.take_line(&line) == Next::Leave {
                        return Next::Leave;
                    }
                }
                LoopMessage::Unreadable(reason) => {
                    let _ = writeln!(self.err, "[could not read input: {reason}]");
                }
                LoopMessage::Signal => return Next::Leave,
                LoopMessage::Eof => self.is_over = true,
            }
        }
    }

    /// Ends the chat here and tells how it goes on.
    fn finish(mut self, next: Next, messages: &mpsc::Receiver<LoopMessage>) -> Result<(), String> {
        let _ = self.printer.finish(self.out);
        let words = self.client.finish(|limit| {
            let end = Instant::now() + limit;
            loop {
                let left = end.saturating_duration_since(Instant::now());
                match messages.recv_timeout(left) {
                    Ok(LoopMessage::Link(message)) => return Some(message),
                    Ok(_) => {}
                    Err(_) => return None,
                }
            }
        });
        match next {
            Next::Fail(reason) => Err(reason),
            Next::Leave => {
                if let Some(words) = words {
                    let _ = writeln!(self.err, "{words}");
                }
                Ok(())
            }
            Next::Done | Next::GoOn => Ok(()),
        }
    }

    /// Shows what is new and finds out whether the chat goes on.
    fn follow(&mut self) -> Next {
        loop {
            let events = self.client.take_events();
            if events.is_empty() {
                break;
            }
            for event in events {
                match self.show(event) {
                    Ok(None) => {}
                    Ok(Some(failure)) => return Next::Fail(failure),
                    Err(err) => return Next::Fail(format!("failed to write output: {err}")),
                }
            }
        }
        if let Err(err) = self.show_older_work() {
            return Next::Fail(format!("failed to write output: {err}"));
        }
        self.next()
    }

    fn next(&mut self) -> Next {
        let error = || String::from("the agent stopped unexpectedly");
        if self.client.has_no_agent() {
            return Next::Fail(self.last_error.take().unwrap_or_else(error));
        }
        if !self.is_over {
            return Next::GoOn;
        }
        if !self.has_sent {
            return Next::Done;
        }
        if self.unsent {
            return Next::Fail(
                self.last_error
                    .take()
                    .unwrap_or_else(|| String::from("a message was not sent")),
            );
        }
        if *self.client.link() == Link::Down {
            return Next::Fail(self.last_error.take().unwrap_or_else(error));
        }
        if !self.client.can_answer() {
            // The chat is not here yet, or it comes back.
            return Next::GoOn;
        }
        if self.client.prompts.front().is_some() {
            // The default answer, because nobody can give another one.
            let _ = writeln!(self.out, "\n[no more input — the open request was denied]");
            self.client.deny_all();
            return self.follow();
        }
        if self.client.is_settled()
            && self
                .client
                .chat()
                .is_some_and(|chat| chat.run_state == creso_agents::AgentRunState::Error)
        {
            return Next::Fail(self.last_error.take().unwrap_or_else(error));
        }
        let waiting = self.client.waiting();
        let waits = !waiting.is_paused && !waiting.texts.is_empty();
        if !self.client.is_settled() || self.client.is_working() || waits {
            return Next::GoOn;
        }
        if self.client.was_interrupted() {
            return Next::Fail(String::from(
                "the chat manager ended while the agent was working",
            ));
        }
        Next::Done
    }

    /// Prints `event`. Returns why the chat cannot go on, if that is what it says.
    fn show(&mut self, event: Event) -> io::Result<Option<String>> {
        let prompts = &self.client.prompts;
        let line = match event {
            // The echo was typed right here.
            Event::Said { old: true, .. }
            | Event::Chats(..)
            | Event::Echo(_)
            | Event::Chat { opened: None, .. } => return Ok(None),
            Event::Said { delta, .. } => {
                self.printer.say(&delta, self.out)?;
                return Ok(None);
            }
            Event::Chat {
                opened: Some(title),
                ..
            } => format!("[chat] {}", sanitize_line(&title)),
            Event::Connected { session, account } => {
                let account = account.filter(|label| !label.is_empty());
                let account =
                    account.map_or_default(|label| format!(" account={}", sanitize_line(&label)));
                format!("[connected] session={}{account}", sanitize_line(&session))
            }
            Event::TurnEnded => {
                self.printer.end_turn(self.out)?;
                return Ok(None);
            }
            Event::Prompts(synced) => {
                self.printer.follow(&synced, prompts, self.out)?;
                return Ok(None);
            }
            Event::Allowed(what) => format!("[auto-approved] {}", sanitize_line(&what)),
            Event::Notice(text) => format!("[notice] {}", sanitize_multiline(&text)),
            Event::Error(text) => {
                self.last_error = Some(sanitize_line(&text));
                format!("[error] {}", sanitize_multiline(&text))
            }
            Event::Returned(text) => {
                self.unsent = true;
                format!("[not sent] {}", sanitize_multiline(&text))
            }
            Event::Failed(why) => return Ok(Some(why)),
        };
        self.printer.line(&line, prompts, self.out)?;
        Ok(None)
    }

    /// Tells which chats of an older version the chat waits for.
    fn show_older_work(&mut self) -> io::Result<()> {
        let waits_for = match self.client.link() {
            Link::Waiting(report) => Some(wording::older_works(report)),
            _ => None,
        };
        if waits_for != self.waits_for {
            if let Some(line) = &waits_for {
                let line = format!("[waiting] {line}");
                self.printer.line(&line, &self.client.prompts, self.out)?;
            }
            self.waits_for = waits_for;
        }
        Ok(())
    }

    fn take_line(&mut self, line: &str) -> Next {
        let trimmed = line.trim();
        if let Input::Command(command, value) = classify(trimmed, &[]) {
            match command.id {
                CommandId::Quit if value.is_empty() => return Next::Leave,
                CommandId::Cancel if value.is_empty() => {
                    self.client.cancel();
                    let _ = self
                        .printer
                        .line("[cancelled]", &self.client.prompts, self.out);
                    return Next::GoOn;
                }
                CommandId::Mode | CommandId::Effort => {
                    let answer = self
                        .change_setting(command.id, value)
                        .unwrap_or_else(|refusal| refusal);
                    let line = format!("[{}] {answer}", command.name);
                    // An open question stays open, whatever the new mode allows.
                    let _ = self.printer.line(&line, &self.client.prompts, self.out);
                    return Next::GoOn;
                }
                _ => {}
            }
        }
        if let Some(prompt) = self.client.prompts.front().cloned() {
            if let Err(hint) = self.answer(&prompt, trimmed) {
                let _ = write!(self.out, "{hint}");
                let _ = self.out.flush();
            }
            return Next::GoOn;
        }
        if !trimmed.is_empty() {
            self.has_sent = true;
            self.client.send(line.to_owned());
        }
        Next::GoOn
    }

    /// Runs `/mode` or `/effort` and returns what to tell the user. Without a value, it lists
    /// them.
    fn change_setting(&mut self, command: CommandId, value: &str) -> Result<String, String> {
        let settings = &mut self.client.settings;
        if command == CommandId::Effort {
            if value.is_empty() {
                let efforts = settings.efforts().iter();
                let efforts: Vec<&str> = efforts.map(|effort| effort.value.as_str()).collect();
                return Ok(settings.effort_value().map_or_else(
                    || settings.no_efforts(),
                    |current| format!("{current} (available: {})", efforts.join(", ")),
                ));
            }
            let change = settings.set_effort(value)?;
            let effort = settings.effort_value().filter(|_| change.is_some());
            let answer = effort.map_or_else(
                || String::from("The effort is set once the agent is connected."),
                |effort| format!("now {effort}"),
            );
            self.client.change(change.into_iter().collect());
            return Ok(answer);
        }
        let available = mode_values(&settings.modes());
        if value.is_empty() {
            let current = settings.mode().value();
            return Ok(format!("{current} (available: {available})"));
        }
        let mode = ChatMode::parse(value)
            .ok_or_else(|| format!("Unknown mode '{value}'. Available: {available}."))?;
        let changes = settings.set_mode(mode)?;
        self.client.change(changes);
        Ok(if mode == ChatMode::FullAuto {
            String::from(FULL_AUTO_WARNING)
        } else {
            format!("now {}: the agent {}", mode.value(), mode.description())
        })
    }

    /// Answers `prompt`, or returns a hint when `input` is no answer, so the prompt stays open.
    fn answer(&mut self, prompt: &PendingPrompt, input: &str) -> Result<(), &'static str> {
        match prompt {
            PendingPrompt::Permission(request) => {
                let reply = parse_permission_choice(input, &request.options)
                    .ok_or("Unrecognized choice. Enter an option number or 'n': ")?;
                let option_id = reply_option_id(reply, &request.options);
                self.client.answer_permission(request, option_id);
            }
            PendingPrompt::Plan(plan) => {
                let accepted = match input.to_ascii_lowercase().as_str() {
                    "y" | "yes" | "accept" => true,
                    "" | "n" | "no" | "reject" => false,
                    _ => return Err("Please answer 'y' or 'n' [y/N]: "),
                };
                self.client.answer_plan(&plan.request_id, accepted);
            }
        }
        Ok(())
    }
}

fn spawn_stdin_reader<R: BufRead + Send + 'static>(
    mut stdin: R,
    tx: mpsc::Sender<LoopMessage>,
) -> io::Result<()> {
    thread::Builder::new()
        .name(String::from("creso-cli-stdin"))
        .spawn(move || {
            let mut buf = String::new();
            let mut is_first = true;
            loop {
                buf.clear();
                match stdin.read_line(&mut buf) {
                    Ok(0) => {
                        let _ = tx.send(LoopMessage::Eof);
                        break;
                    }
                    // The line that is not UTF-8 was read: the next one can be fine.
                    Err(err) if err.kind() == io::ErrorKind::InvalidData => {
                        let reason = String::from("the line is not UTF-8 text and was not sent");
                        if tx.send(LoopMessage::Unreadable(reason)).is_err() {
                            break;
                        }
                    }
                    Err(err) => {
                        let _ = tx.send(LoopMessage::Unreadable(err.to_string()));
                        let _ = tx.send(LoopMessage::Eof);
                        break;
                    }
                    Ok(_) => {
                        let mut line = buf.trim_end_matches(['\r', '\n']);
                        // Windows PowerShell puts a byte order mark in front of what it pipes.
                        if std::mem::take(&mut is_first) {
                            line = line.strip_prefix('\u{feff}').unwrap_or(line);
                        }
                        let line = line.to_owned();
                        if tx.send(LoopMessage::Input(line)).is_err() {
                            break;
                        }
                    }
                }
            }
        })
        .map(drop)
}

#[cfg(test)]
mod tests;
