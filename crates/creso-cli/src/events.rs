//! What a chat says as plain text, one line after the other.

use std::collections::HashMap;
use std::io::{self, Write};

use creso_agents::ToolCallStatus;

use crate::client::Delta;
use crate::prompts::{PromptQueue, Synced};
use crate::sanitize::{sanitize_line, sanitize_multiline};

const PROMPT_CLOSED: &str =
    "[pending prompt closed — it was answered elsewhere, or the turn ended]";

/// Which stream of the answer is in the middle of a line.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Stream {
    #[default]
    Idle,
    Text,
    Thinking,
}

/// Writes a chat as plain text.
#[derive(Debug, Default)]
pub(crate) struct Printer {
    stream: Stream,
    /// A request is on the screen and waits for its answer.
    asks: bool,
    /// Output of the agent that came while a request was open, printed after the answer.
    held: Vec<u8>,
    /// Label and last printed status of each unfinished tool call, by call ID.
    tools: HashMap<String, (String, ToolCallStatus)>,
}

impl Printer {
    /// Prints what is new in the transcript.
    pub(crate) fn say(&mut self, delta: &Delta, out: &mut dyn Write) -> io::Result<()> {
        if !self.asks {
            self.print(delta, out)?;
            return out.flush();
        }
        // Nothing may scroll the open question away or imitate another one below it.
        let mut held = std::mem::take(&mut self.held);
        let result = self.print(delta, &mut held);
        self.held = held;
        result
    }

    fn print(&mut self, delta: &Delta, out: &mut dyn Write) -> io::Result<()> {
        match delta {
            Delta::StartOver => self.end_line(out),
            Delta::User(text) => self.print_block("[message]", text, out),
            Delta::Note(text) => self.print_block("[notice]", text, out),
            Delta::Text(text) => self.print_stream(Stream::Text, text, out),
            Delta::Thinking(text) => self.print_stream(Stream::Thinking, text, out),
            Delta::Tool {
                call_id,
                label,
                status,
            } => self.print_tool(call_id, label, *status, out),
        }
    }

    fn print_block(&mut self, mark: &str, text: &str, out: &mut dyn Write) -> io::Result<()> {
        self.end_line(out)?;
        writeln!(out, "{mark} {}", sanitize_multiline(text).trim_end())
    }

    fn print_stream(&mut self, kind: Stream, text: &str, out: &mut dyn Write) -> io::Result<()> {
        if self.stream != kind {
            self.end_line(out)?;
        }
        let mut clean = sanitize_multiline(text);
        if self.stream == Stream::Idle {
            // The paragraph after a tool starts on a line of its own already.
            clean = clean.trim_start_matches('\n').to_owned();
        }
        if clean.is_empty() {
            return Ok(());
        }
        if kind == Stream::Thinking && self.stream != kind {
            write!(out, "[thinking] ")?;
        }
        self.stream = kind;
        write!(out, "{clean}")
    }

    /// Prints a tool call when its label or status changed.
    fn print_tool(
        &mut self,
        call_id: &str,
        label: &str,
        status: ToolCallStatus,
        out: &mut dyn Write,
    ) -> io::Result<()> {
        let known = self.tools.get(call_id);
        let label = match sanitize_line(label) {
            label if label.is_empty() => known.map(|(label, _)| label.clone()),
            label => Some(label),
        };
        let Some(label) = label else {
            return Ok(());
        };
        let unchanged = known.is_some_and(|(old, printed)| *old == label && *printed == status);
        if matches!(status, ToolCallStatus::Completed | ToolCallStatus::Failed) {
            self.tools.remove(call_id);
        } else if !call_id.is_empty() {
            self.tools
                .insert(call_id.to_owned(), (label.clone(), status));
        }
        if unchanged {
            return Ok(());
        }
        self.end_line(out)?;
        writeln!(out, "[tool:{}] {label}", status_label(status))
    }

    /// Prints a line of this program. An open request is shown again below it.
    pub(crate) fn line(
        &mut self,
        line: &str,
        prompts: &PromptQueue,
        out: &mut dyn Write,
    ) -> io::Result<()> {
        self.release(out)?;
        self.end_line(out)?;
        writeln!(out, "{line}")?;
        self.show_front(prompts, out)
    }

    /// The agent finished its answer.
    pub(crate) fn end_turn(&mut self, out: &mut dyn Write) -> io::Result<()> {
        if self.asks {
            return Ok(());
        }
        self.end_line(out)?;
        out.flush()
    }

    /// Shows what changed in the open requests.
    pub(crate) fn follow(
        &mut self,
        synced: &Synced,
        prompts: &PromptQueue,
        out: &mut dyn Write,
    ) -> io::Result<()> {
        if synced.closed {
            self.release(out)?;
            self.end_line(out)?;
            writeln!(out, "{PROMPT_CLOSED}")?;
        }
        if synced.front || synced.closed {
            return self.show_front(prompts, out);
        }
        if synced.queued {
            write!(out, "{}", prompts.render_queued())?;
        }
        out.flush()
    }

    /// Prints the held output and then the next open request, if there is one.
    pub(crate) fn show_front(
        &mut self,
        prompts: &PromptQueue,
        out: &mut dyn Write,
    ) -> io::Result<()> {
        self.release(out)?;
        let front = prompts.render_front();
        self.asks = front.is_some();
        if let Some(prompt) = front {
            self.end_line(out)?;
            write!(out, "{prompt}")?;
        }
        out.flush()
    }

    /// Prints what an open request still held back when the chat ends.
    pub(crate) fn finish(&mut self, out: &mut dyn Write) -> io::Result<()> {
        if self.asks {
            writeln!(out)?;
        }
        self.release(out)?;
        self.end_line(out)?;
        out.flush()
    }

    /// Prints the output held back while a request was open.
    fn release(&mut self, out: &mut dyn Write) -> io::Result<()> {
        out.write_all(&std::mem::take(&mut self.held))
    }

    fn end_line(&mut self, out: &mut dyn Write) -> io::Result<()> {
        if self.stream != Stream::Idle {
            writeln!(out)?;
            self.stream = Stream::Idle;
        }
        Ok(())
    }
}

const fn status_label(status: ToolCallStatus) -> &'static str {
    match status {
        ToolCallStatus::Pending => "pending",
        ToolCallStatus::Running => "running",
        ToolCallStatus::Completed => "done",
        ToolCallStatus::Failed => "failed",
    }
}

#[cfg(test)]
mod tests;
