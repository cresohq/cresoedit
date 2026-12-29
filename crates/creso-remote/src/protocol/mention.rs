//! What the companion offers for `/` and `@` in a message, and what the user picked from it.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::reply::Reply;

/// Most files and most skills one prompt may mention.
const MAX_MENTIONS: usize = 20;
/// Longest path and longest words of a mention, in bytes.
const MAX_MENTION_BYTES: usize = 4096;
/// Longest text the files are searched for; a longer one finds nothing.
pub(crate) const MAX_FILE_QUERY_BYTES: usize = 256;

/// A command of the chat's agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptCommandDto {
    /// Name without the leading slash.
    pub name: String,
    /// What it does, possibly empty.
    pub description: String,
    /// What can follow the name.
    pub input_hint: Option<String>,
}

/// A skill saved in CresoEdit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptSkillDto {
    /// Its name.
    pub name: String,
    /// The first line of its text.
    pub description: String,
}

/// Response of `GET /api/v1/workspaces/{ws}/chats/{chat}/commands`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptCommandsDto {
    /// Commands of the agent. They only work at the start of a message.
    pub commands: Vec<PromptCommandDto>,
    /// The user's skills.
    pub skills: Vec<PromptSkillDto>,
}

/// Dropped without an answer when the chat is not open.
pub type PromptCommandsReply = Reply<PromptCommandsDto>;

/// A file or folder of the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileMatchDto {
    /// Path from the project's folder, with `/` and without one at the end.
    pub path: String,
    /// Whether it is a folder.
    pub folder: bool,
}

/// Response of `GET /api/v1/workspaces/{ws}/files`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileMatchesResponse {
    /// The best matches, best first.
    pub files: Vec<FileMatchDto>,
}

/// Why there are no files to pick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindFilesError {
    /// The file menu is turned off in Settings → Agents.
    Off,
    /// No CresoEdit shows the project.
    NotOpen,
    /// The project was opened just now and its files are not listed yet.
    Loading,
}

impl FindFilesError {
    /// Message shown on the phone.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::Off => "The @ menu for files is turned off in CresoEdit (Settings → Agents).",
            Self::NotOpen => "Open this project in CresoEdit on the computer to pick its files.",
            Self::Loading => {
                "CresoEdit is still listing the files of this project. Try again in a moment."
            }
        }
    }
}

/// The best matches for a query, or why there are none.
pub type FindFilesReply = Reply<Result<Vec<FileMatchDto>, FindFilesError>>;

/// A file or folder the user picked for a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileMention {
    /// [`FileMatchDto::path`]
    pub path: String,
    /// The words that stand for it in the message, such as `@main.rs`.
    pub text: String,
}

impl FileMention {
    /// The place of the file in the folder `root`, or `None` when the path does not stay in it.
    /// Says nothing about links, or whether the file exists.
    #[must_use]
    pub fn path_in(&self, root: &Path) -> Option<PathBuf> {
        let mut path = root.to_path_buf();
        let mut parts = Path::new(&self.path).components().peekable();
        parts.peek()?;
        for part in parts {
            let Component::Normal(part) = part else {
                return None;
            };
            path.push(part);
        }
        Some(path)
    }
}

/// A skill the user picked for a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillMention {
    /// [`PromptSkillDto::name`]
    pub name: String,
    /// The words that stand for it in the message, such as `/review`.
    pub text: String,
}

/// What the user picked for a message. Older clients omit both.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptMentions {
    /// Files and folders of the project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileMention>,
    /// Skills, which the agent gets with their text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<SkillMention>,
}

impl PromptMentions {
    /// Whether the user picked nothing.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.files.is_empty() && self.skills.is_empty()
    }

    /// Checks how many and how long they are.
    pub(crate) fn check_limits(&self) -> Result<(), MentionError> {
        let files = self.files.iter().flat_map(|file| [&file.path, &file.text]);
        let skills = (self.skills.iter()).flat_map(|skill| [&skill.name, &skill.text]);
        let fits = self.files.len() <= MAX_MENTIONS
            && self.skills.len() <= MAX_MENTIONS
            && files
                .chain(skills)
                .all(|text| text.len() <= MAX_MENTION_BYTES);
        fits.then_some(()).ok_or(MentionError::TooMany)
    }
}

/// Why something the user picked cannot go with a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MentionError {
    /// More than `MAX_MENTIONS`, or a path that is far too long.
    TooMany,
    /// The file menu is turned off in Settings → Agents.
    FilesOff,
    /// This path is not in the project.
    File(String),
    /// The files could not be looked up, because of this.
    Unreachable(String),
    /// There is no skill with this name.
    Skill(String),
}

impl MentionError {
    /// Message shown on the phone.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::TooMany => format!("Attach at most {MAX_MENTIONS} files to one message."),
            Self::FilesOff => FindFilesError::Off.message().to_owned(),
            Self::File(path) => format!("‘{path}’ is not in this project any more. Remove it."),
            Self::Unreachable(reason) => {
                format!("CresoEdit could not look up the attached files: {reason}")
            }
            Self::Skill(name) => format!("The skill ‘{name}’ does not exist any more. Remove it."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_paths_below_the_project_are_joined() {
        for (path, wanted) in [
            ("src/main.rs", Some("/p/src/main.rs")),
            ("src/", Some("/p/src")),
            ("my file.txt", Some("/p/my file.txt")),
            ("", None),
            (".", None),
            ("..", None),
            ("src/../../key", None),
            ("/etc/passwd", None),
        ] {
            let mention = FileMention {
                path: path.into(),
                text: String::new(),
            };
            let found = mention.path_in(Path::new("/p"));
            assert_eq!(found.as_deref(), wanted.map(Path::new), "{path}");
        }
    }

    #[test]
    fn a_message_holds_a_limited_number_of_files() {
        let file = |path: &str| FileMention {
            path: path.into(),
            text: "@a".into(),
        };
        let mentions = |files| PromptMentions {
            files,
            skills: Vec::new(),
        };
        let most = vec![file("a"); MAX_MENTIONS];
        assert_eq!(mentions(most.clone()).check_limits(), Ok(()));
        let more = [most, vec![file("a")]].concat();
        for files in [more, vec![file(&"a".repeat(MAX_MENTION_BYTES + 1))]] {
            assert_eq!(mentions(files).check_limits(), Err(MentionError::TooMany));
        }
    }
}
