//! Messages shared with the app name its settings pages. In the terminal they name the
//! `cresocli config` command instead.

use creso_chats_client::store::{StoreError, StoreProblem};
use creso_manager::WorkReport;

use crate::sanitize::sanitize_line;

const DELEGATION: &str = "Settings → Delegation";
const PROVIDERS: &str = "Settings → Providers";

/// What to say in place of a phrase, the most specific one first. The last two entries catch
/// every other mention: API keys and model servers can only be set up in the app.
const PHRASES: &[(&str, &str)] = &[
    (
        "Delegation is turned off in Settings → Delegation.",
        "Delegation is turned off. Turn it on with `cresocli config delegation on`.",
    ),
    (
        "in Settings → Delegation",
        "with `cresocli config delegation add <provider>`",
    ),
    (
        "Sign in to this account in Settings → Providers",
        "Sign in to this account with `cresocli config account login <provider> <account>`",
    ),
    (
        "Try signing in via Settings → Providers",
        "Sign in with `cresocli config account login <provider>`",
    ),
    (
        "nstall it in Settings → Providers",
        "nstall it, then check with `cresocli --list-providers`",
    ),
    (
        "Re-check it in Settings → Providers",
        "Check it with `cresocli --list-providers`",
    ),
    (DELEGATION, "`cresocli config delegation`"),
    (
        PROVIDERS,
        "the CresoEdit app, or pick another account with `cresocli config account use <provider> <account>`",
    ),
];

/// `message` with the commands of this program in place of the app's settings pages.
pub(crate) fn for_terminal(message: &str) -> String {
    let mut text = message.to_owned();
    if text.contains(DELEGATION) || text.contains(PROVIDERS) {
        for (phrase, command) in PHRASES {
            text = text.replace(phrase, command);
        }
    }
    text
}

const UPDATE: &str = "A newer version of CresoEdit saved these chats. Update this program with \
`cresocli update`, then start it again.";

/// Why a chat has to wait before it is there, and for which chats.
pub(crate) fn older_works(report: &WorkReport) -> String {
    older_version_works(report, "this chat starts after that")
}

/// What an older version still works on, and what happens `then`.
pub(crate) fn older_version_works(report: &WorkReport, then: &str) -> String {
    let titles: Vec<&str> = report.work.iter().map(|work| work.title.as_str()).collect();
    let mut line = format!("An older version of CresoEdit still works, and {then}");
    if !titles.is_empty() {
        line.push_str(": ");
        line.push_str(&sanitize_line(&titles.join(", ")));
    }
    line
}

/// Why the chats of the project cannot be shown.
pub(crate) fn not_loaded(error: &StoreError) -> String {
    match error {
        StoreError::NewerVersion => UPDATE.to_owned(),
        error => format!("The chats could not be loaded: {error}."),
    }
}

/// Something about the saved chats the user has to know.
pub(crate) fn problem(problem: &StoreProblem) -> String {
    let title = |chat: &Option<String>| {
        let quoted = chat.as_ref().map(|title| format!(" “{title}”"));
        quoted.unwrap_or_default()
    };
    match problem {
        StoreProblem::SetAside { chat, kept } => format!(
            "The saved chat{} is damaged. Its file was kept as {}.",
            title(chat),
            kept.display()
        ),
        StoreProblem::OldDamaged { file } => format!(
            "{} is damaged. What could be read was taken over.",
            file.display()
        ),
        StoreProblem::Unreadable { file, reason } => {
            format!("{} could not be read: {reason}.", file.display())
        }
        StoreProblem::Newer { chat, .. } => format!(
            "A newer version of CresoEdit saved the chat{}. `cresocli update` lets you open it.",
            title(chat)
        ),
        StoreProblem::NotSaved { chat, error } => {
            format!("The last changes of the chat “{chat}” are not saved: {error}.")
        }
        StoreProblem::NotTakenOver(error) => {
            format!("The chats of an earlier version could not be taken over: {error}.")
        }
    }
}

#[cfg(test)]
mod tests {
    use creso_agents::{AgentError, ProviderId};

    use super::*;

    #[test]
    fn messages_of_the_shared_crate_name_commands() {
        let claude = ProviderId::Claude;
        for (message, command) in [
            (
                String::from(
                    "Claude Code CLI is not installed — install it in Settings → Providers.",
                ),
                "cresocli --list-providers",
            ),
            (
                AgentError::MissingApiKey(claude).to_string(),
                "cresocli config account use",
            ),
            (
                AgentError::RejectedApiKey(claude).to_string(),
                "cresocli config account use",
            ),
            (
                String::from("Delegation is turned off in Settings → Delegation."),
                "cresocli config delegation on",
            ),
            (
                String::from("Signed out. Sign in to this account in Settings → Providers."),
                "cresocli config account login",
            ),
        ] {
            let shown = for_terminal(&message);
            assert!(shown.contains(command), "{shown}");
            assert!(!shown.contains("Settings →"), "{shown}");
        }
        assert_eq!(for_terminal("Nothing to replace"), "Nothing to replace");
    }
}
