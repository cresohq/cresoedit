//! A language tool for the tests: mirrors full-text documents and reports every `TODO` with a fix
//! that replaces it by `DONE`. Hovers answer with the offset. Opening a file named `crash.txt`
//! ends the process. Completions offer `TODO` and `DONE` for the word before the cursor (after
//! 1 s for `slow.txt`); formatting removes trailing spaces. In `.css` files every `#` with three
//! hex digits is reported as a color; picked colors come back as `#rrggbb`, except for the
//! literal `#bad`, which gets an answer with a line break.
//!
//! Navigation is word based (see `navigation.rs`), and every report of a text file carries a
//! `todo` decoration set with a gutter flag on each line that holds a `TODO`, unless the host
//! hid that set.
//!
//! A file named `late.txt` is answered with an empty report; its problems follow on their own,
//! after one report for an older revision and one outside the text. A hover at offset 99 is
//! answered only when the next hover arrives.

#[path = "fake_language/navigation.rs"]
mod navigation;

use std::collections::HashMap;

use creso_extension_api::editors::Replacement;
use creso_extension_api::language::{
    self, ChangedParams, ColorDecoration, CompleteParams, CompletionItem, Completions, Diagnostic,
    Fix, FormatColorParams, FormatParams, Formatted, FormattedColor, Hover, HoverParams,
    OpenedParams, Report, Severity, method,
};
use creso_extension_api::session::{
    self, Context, Handle, Incoming, Notifier, Reply, Responder, Service,
};

#[derive(Default)]
struct Lint {
    documents: HashMap<Handle, String>,
    /// Paths of the open documents, for navigation answers.
    paths: HashMap<Handle, String>,
    /// Whether the host hid the `todo` decorations.
    hide_todo: bool,
    notifier: Option<Notifier>,
    /// The hover at offset 99.
    waiting: Option<Responder>,
}

/// Reports a problem at `start` for `revision` without a request.
fn publish(notifier: &Notifier, handle: Handle, revision: u64, start: usize) {
    let mut late = report("TODO");
    if let Some(item) = late.diagnostics.iter_mut().flatten().next() {
        item.range = start..start + 4;
        item.fixes.clear();
    }
    late.decorations = None;
    notifier.publish(handle, revision, &late);
}

fn reply(value: &impl serde::Serialize) -> Reply {
    serde_json::to_value(value).map_or_else(|error| Reply::Error(error.to_string()), Reply::Value)
}

/// Colors of a `.css` file, problems of every other file.
fn report_for(path: &str, text: &str) -> Report {
    if !std::path::Path::new(path)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("css"))
    {
        return report(text);
    }
    let colors = text
        .match_indices('#')
        .filter(|(start, _)| {
            text.get(start + 1..start + 4)
                .is_some_and(|digits| digits.chars().all(|c| c.is_ascii_hexdigit()))
        })
        .map(|(start, _)| ColorDecoration {
            range: start..start + 4,
            rgba: [255, 255, 255, 255],
        })
        .collect();
    Report::colors(colors)
}

fn format_color(params: &FormatColorParams) -> Option<FormattedColor> {
    let [red, green, blue, _] = params.rgba;
    let text = match params.literal.as_str() {
        "#bad" => "#bad\n".to_owned(),
        literal if literal.starts_with('#') => format!("#{red:02x}{green:02x}{blue:02x}"),
        _ => return None,
    };
    Some(FormattedColor { text })
}

fn report(text: &str) -> Report {
    report_with(text, false)
}

fn report_with(text: &str, hide_todo: bool) -> Report {
    let diagnostics = text
        .match_indices("TODO")
        .map(|(start, _)| Diagnostic {
            range: start..start + 4,
            severity: Severity::Warning,
            message: "Unfinished work".into(),
            code: Some("todo".into()),
            fixes: vec![Fix {
                title: "Mark as done".into(),
                edits: vec![Replacement {
                    range: start..start + 4,
                    text: "DONE".into(),
                }],
            }],
        })
        .collect();
    let report = Report::new(diagnostics);
    if hide_todo {
        report
    } else {
        report.with_decorations(vec![navigation::todo_marks(text)])
    }
}

fn params<T: serde::de::DeserializeOwned>(request: &Incoming) -> Result<T, Reply> {
    serde_json::from_value(request.params.clone()).map_err(|error| Reply::Error(error.to_string()))
}

fn complete(params: &CompleteParams) -> Completions {
    if params.path.ends_with("slow.txt") {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    let before = params
        .line
        .get(..params.offset - params.line_start)
        .unwrap_or_default();
    let word = before
        .rsplit(|c: char| !c.is_alphanumeric())
        .next()
        .unwrap_or_default();
    let items = ["TODO", "DONE"]
        .into_iter()
        .filter(|label| label.starts_with(word))
        .map(|label| CompletionItem {
            detail: Some(format!(
                "revision-free {}",
                params.trigger.as_deref().unwrap_or("-")
            )),
            insert: Some(format!("{label}()")),
            cursor: Some(label.len() + 1),
            ..CompletionItem::new(label)
        })
        .collect();
    Completions { items }
}

fn format(params: &FormatParams) -> Option<Formatted> {
    let trimmed: Vec<&str> = params.text.split('\n').map(str::trim_end).collect();
    let text = trimmed.join("\n");
    (text != params.text).then(|| Formatted::text(text))
}

impl Lint {
    fn handle(&mut self, request: &Incoming) -> Result<Reply, Reply> {
        match request.method.as_str() {
            method::COMPLETE => return Ok(reply(&complete(&params(request)?))),
            method::FORMAT => return Ok(reply(&format(&params(request)?))),
            method::FORMAT_COLOR => return Ok(reply(&format_color(&params(request)?))),
            _ => {}
        }
        let handle = request
            .handle
            .ok_or_else(|| Reply::Error("no handle".into()))?;
        if let Some(answer) =
            navigation::answer(request, self.documents.get(&handle).map(String::as_str))
        {
            return answer;
        }
        match request.method.as_str() {
            method::OPENED => {
                let opened: OpenedParams = params(request)?;
                if opened.path.ends_with("crash.txt") {
                    // Unwinds out of `main`: the host sees a crash, and no core dump is written.
                    std::panic::resume_unwind(Box::new("crash requested"));
                }
                let text = opened.text.unwrap_or_default();
                self.documents.insert(handle, text.clone());
                if let Some(notifier) = &self.notifier
                    && opened.path.ends_with("late.txt")
                {
                    let revision = request.revision.unwrap_or_default();
                    publish(notifier, handle, revision.saturating_sub(1), 0);
                    publish(notifier, handle, revision, text.len());
                    publish(notifier, handle, revision, 5);
                    return Ok(reply(&Report::default()));
                }
                self.hide_todo = opened.hidden_decorations.iter().any(|set| set == "todo");
                let mut report = report_for(&opened.path, &text);
                if self.hide_todo {
                    report.decorations = None;
                }
                let answer = reply(&report);
                self.paths.insert(handle, opened.path);
                Ok(answer)
            }
            method::CHANGED => {
                let changed: ChangedParams = params(request)?;
                let text = self.documents.entry(handle).or_default();
                if let Some(whole) = changed.text {
                    *text = whole;
                }
                for change in changed.changes {
                    let inserted = change.text.unwrap_or_default();
                    text.replace_range(change.range, &inserted);
                }
                Ok(reply(&report_with(text, self.hide_todo)))
            }
            method::SAVED => Ok(reply(&Report::default())),
            method::CLOSED => {
                self.documents.remove(&handle);
                self.paths.remove(&handle);
                Ok(Reply::Value(serde_json::Value::Null))
            }
            method::HOVER => {
                let hover: HoverParams = params(request)?;
                Ok(reply(&Some(Hover {
                    text: format!("offset {}", hover.offset),
                    markdown: false,
                })))
            }
            _ => Err(Reply::Error("unknown method".into())),
        }
    }
}

impl Service for Lint {
    fn start(&mut self, _purpose: &str, _capabilities: &[String], notifier: Notifier) {
        self.notifier = Some(notifier);
    }

    fn call(&mut self, context: &mut Context<'_>, request: Incoming) -> Reply {
        if request.method == method::HOVER {
            if request.params == serde_json::json!({"offset": 99}) {
                self.waiting = context.defer();
                return Reply::Deferred;
            }
            if let Some(responder) = self.waiting.take() {
                responder.reply(reply(&Some(Hover {
                    text: "deferred".into(),
                    markdown: false,
                })));
            }
        }
        self.handle(&request).unwrap_or_else(|error| error)
    }

    fn release(&mut self, handle: Handle) {
        self.documents.remove(&handle);
        self.paths.remove(&handle);
    }
}

fn main() -> std::io::Result<()> {
    session::serve(
        &[
            language::CAPABILITY,
            language::PUBLISH_CAPABILITY,
            language::HOVER_CAPABILITY,
            language::COMPLETION_CAPABILITY,
            language::FORMATTING_CAPABILITY,
            language::COLORS_CAPABILITY,
            language::DEFINITION_CAPABILITY,
            language::REFERENCES_CAPABILITY,
            language::RENAME_CAPABILITY,
            language::DECORATIONS_CAPABILITY,
        ],
        Lint::default(),
    )
}
