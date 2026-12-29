//! What is suggested while typing: commands after `/`, their values, and files after `@`.

use std::ops::Range;
use std::path::Path;

use creso_agents::AgentCommand;
use creso_projects::{MentionSources, ProjectFile, rank_mentions};

use crate::commands::{COMMANDS, Input, ValueKind, classify};
use crate::sanitize::sanitize_line;
use crate::switching::PickerOption;

/// Most files listed after `@`.
const FILE_LIMIT: usize = 50;

/// One entry of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Suggestion {
    pub(crate) label: String,
    pub(crate) detail: String,
    pub(crate) apply: Apply,
}

/// What choosing an entry does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Apply {
    /// Runs `run`; Tab only writes `complete`.
    Command { run: String, complete: String },
    /// Puts `text` in place of the typed `@word`.
    Insert { range: Range<usize>, text: String },
}

/// The open list. Nothing is highlighted until the user chooses with the arrow keys, so Enter
/// never runs something the user did not pick.
#[derive(Debug, Default)]
pub(crate) struct Suggestions {
    pub(crate) items: Vec<Suggestion>,
    pub(crate) selected: Option<usize>,
    pub(crate) title: &'static str,
}

impl Suggestions {
    pub(crate) const fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The entry the user highlighted.
    pub(crate) fn chosen(&self) -> Option<&Suggestion> {
        self.items.get(self.selected?)
    }

    /// The entry Tab completes: the highlighted one, else the first.
    pub(crate) fn completion(&self) -> Option<&Suggestion> {
        self.items.get(self.selected.unwrap_or(0))
    }

    pub(crate) fn move_down(&mut self) {
        let next = self.selected.map_or(0, |index| index + 1);
        if next < self.items.len() {
            self.selected = Some(next);
        }
    }

    /// Goes up; above the first entry, nothing is highlighted again.
    pub(crate) fn move_up(&mut self) {
        self.selected = self.selected.and_then(|index| index.checked_sub(1));
    }
}

/// Where the suggestions come from.
pub(crate) trait Sources {
    /// The commands and skills the agent reported.
    fn agent_commands(&self) -> &[AgentCommand];
    /// The values of a command.
    fn values(&self, kind: ValueKind) -> Vec<PickerOption>;
    /// The files of the project, once they are read.
    fn files(&self) -> &[ProjectFile];
    fn root(&self) -> &Path;
}

/// What fits to `text` with the cursor at `cursor`.
pub(crate) fn suggest(text: &str, cursor: usize, sources: &dyn Sources) -> Suggestions {
    if let Some(range) = mention_at(text, cursor) {
        return suggest_files(text, range, cursor, sources);
    }
    if cursor != text.len() || text.contains('\n') {
        return Suggestions::default();
    }
    let Some(rest) = text.strip_prefix('/') else {
        return Suggestions::default();
    };
    if rest.contains(char::is_whitespace) {
        return suggest_values(text, sources);
    }
    suggest_commands(rest, sources.agent_commands())
}

fn suggest_commands(prefix: &str, agent: &[AgentCommand]) -> Suggestions {
    let prefix = prefix.to_ascii_lowercase();
    let own = COMMANDS.iter().map(|command| {
        let run = format!("/{}", command.name);
        let complete = if command.values == ValueKind::None {
            run.clone()
        } else {
            format!("{run} ")
        };
        (command.name, command.help.to_owned(), run, complete)
    });
    let is_own = |name: &str| matches!(classify(&format!("/{name}"), &[]), Input::Command(..));
    let from_agent = agent
        .iter()
        .filter(|command| !is_own(&command.name))
        .map(|command| {
            let run = format!("/{}", command.name);
            let complete = if command.input_hint.is_some() {
                command.invocation()
            } else {
                run.clone()
            };
            let description = command.description.lines().next().unwrap_or_default();
            (
                command.name.as_str(),
                sanitize_line(description),
                run,
                complete,
            )
        });
    let (mut first, mut rest) = (Vec::new(), Vec::new());
    for (name, detail, run, complete) in own.chain(from_agent) {
        let name = name.to_ascii_lowercase();
        let list = if name.starts_with(&prefix) {
            &mut first
        } else if name.contains(&prefix) {
            &mut rest
        } else {
            continue;
        };
        list.push(Suggestion {
            label: sanitize_line(&run),
            detail,
            apply: Apply::Command { run, complete },
        });
    }
    first.append(&mut rest);
    Suggestions {
        items: first,
        selected: None,
        title: "Commands",
    }
}

fn suggest_values(text: &str, sources: &dyn Sources) -> Suggestions {
    let Input::Command(command, typed) = classify(text, &[]) else {
        return Suggestions::default();
    };
    let typed = typed.to_lowercase();
    let mut values = sources.values(command.values);
    let starts = |option: &PickerOption| {
        option.value.to_lowercase().starts_with(&typed)
            || option.label.to_lowercase().starts_with(&typed)
    };
    values.retain(|option| {
        starts(option)
            || option.value.to_lowercase().contains(&typed)
            || option.label.to_lowercase().contains(&typed)
    });
    values.sort_by_key(|option| !starts(option));
    let items = values
        .into_iter()
        .map(|option| {
            let run = format!("/{} {}", command.name, option.value);
            let detail = if option.label.eq_ignore_ascii_case(&option.value)
                || option.detail.contains(&option.label)
            {
                option.detail
            } else {
                format!("{} · {}", option.label, option.detail)
            };
            Suggestion {
                label: sanitize_line(&option.value),
                detail: sanitize_line(detail.trim_end_matches(" · ")),
                apply: Apply::Command {
                    complete: run.clone(),
                    run,
                },
            }
        })
        .collect();
    Suggestions {
        items,
        selected: None,
        title: "Values",
    }
}

/// The whole `@word` the cursor is in or behind. An `@` inside a word, as in a mail address, is none.
pub(crate) fn mention_at(text: &str, cursor: usize) -> Option<Range<usize>> {
    let before = text.get(..cursor)?;
    let start = before
        .rfind(char::is_whitespace)
        .and_then(|space| {
            before
                .get(space..)?
                .chars()
                .next()
                .map(|ch| space + ch.len_utf8())
        })
        .unwrap_or(0);
    let after = text.get(cursor..)?;
    let length = after.find(char::is_whitespace).unwrap_or(after.len());
    before
        .get(start..)?
        .starts_with('@')
        .then_some(start..cursor + length)
}

/// Files that fit to the part of the `@word` in `word` before the cursor.
fn suggest_files(
    text: &str,
    word: Range<usize>,
    cursor: usize,
    sources: &dyn Sources,
) -> Suggestions {
    let after = text.get(word.end..).unwrap_or_default();
    // The inserted name brings its own space.
    let range = word.start..word.end + usize::from(after.starts_with(' '));
    let query = text
        .get(word.start..cursor)
        .and_then(|word| word.strip_prefix('@'))
        .unwrap_or_default();
    let ranked = rank_mentions(
        &MentionSources {
            root: Some(sources.root()),
            files: sources.files(),
            folders: &[],
            recent: &[],
        },
        query,
        FILE_LIMIT,
    );
    let items = ranked
        .into_iter()
        .map(|file| {
            let quoted = file.display.contains(char::is_whitespace);
            let text = if quoted {
                format!("@\"{}\" ", file.display)
            } else {
                format!("@{} ", file.display)
            };
            Suggestion {
                label: sanitize_line(&file.display),
                detail: String::new(),
                apply: Apply::Insert {
                    range: range.clone(),
                    text,
                },
            }
        })
        .collect();
    Suggestions {
        items,
        selected: None,
        title: "Files",
    }
}

#[cfg(test)]
mod tests;
