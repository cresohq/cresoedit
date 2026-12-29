//! Names a chat for a launch: the notification of an agent that asks opens it by this text.

use std::fmt;
use std::fmt::Write as _;
use std::path::PathBuf;

use crate::file_uri::percent_decode;

/// Start of the argument that opens a chat, followed by the text of a [`ChatLink`].
pub const CHAT_ARG_PREFIX: &str = "--chat=";
/// Start of the text of every link.
const SCHEME: &str = "creso-chat:";

/// One chat of a project, which may be on another computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatLink {
    /// The project as `CresoEdit` names it, also `ssh://host/path`.
    pub project: PathBuf,
    /// The id of the chat.
    pub chat_id: String,
}

impl fmt::Display for ChatLink {
    /// The link as one word: everything but letters, digits, `-`, `_`, `.`, and `/` is escaped.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(SCHEME)?;
        escape(&self.chat_id, f)?;
        f.write_char(':')?;
        escape(&self.project.to_string_lossy(), f)
    }
}

impl ChatLink {
    /// Reads the text of a link. `None` for any other text.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (chat_id, project) = text.strip_prefix(SCHEME)?.split_once(':')?;
        let (chat_id, project) = (percent_decode(chat_id)?, percent_decode(project)?);
        (!chat_id.is_empty() && !project.is_empty()).then(|| Self {
            project: project.into(),
            chat_id,
        })
    }

    /// The argument that makes a launch open this chat.
    #[must_use]
    pub fn argument(&self) -> String {
        format!("{CHAT_ARG_PREFIX}{self}")
    }
}

fn escape(text: &str, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_./".contains(&byte) {
            f.write_char(char::from(byte))?;
        } else {
            write!(f, "%{byte:02X}")?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::ChatLink;

    #[test]
    fn a_link_names_the_chat_again() {
        for project in ["/home/u/my app", "ssh://dev:22/srv/ä%20", "/a:b"] {
            let link = ChatLink {
                project: project.into(),
                chat_id: String::from("chat:1 %"),
            };
            let text = link.to_string();
            assert!(!text.contains(' '), "{text}");
            assert_eq!(ChatLink::parse(&text), Some(link), "{text}");
        }
        for other in [
            "",
            "thread",
            "creso-chat:",
            "creso-chat:a:",
            "creso-chat::b",
        ] {
            assert_eq!(ChatLink::parse(other), None, "{other}");
        }
    }
}
