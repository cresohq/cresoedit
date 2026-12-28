//! Messages shared with the app name its settings pages. In the terminal they name the
//! `cresocli config` command instead.

use serde_json::Value;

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
        "install it from Settings → Providers",
        "install it, then check with `cresocli --list-providers`",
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

/// A tool result with [`for_terminal`] applied only to why a run failed or was skipped.
///
/// Answers and file names of a subagent stay as they are.
pub(crate) fn errors_for_terminal(mut result: Value) -> Value {
    for key in ["error", "reason"] {
        if let Some(Value::String(message)) = result.get_mut(key) {
            *message = for_terminal(message);
        }
    }
    result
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
                AgentError::NotInstalled(claude).to_string(),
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

    #[test]
    fn an_answer_that_quotes_the_app_stays() {
        let page = "See Settings → Providers";
        let shown = errors_for_terminal(serde_json::json!({ "answer": page, "error": page }));
        assert_eq!(shown.get("answer"), Some(&Value::from(page)));
        assert_ne!(shown.get("error"), Some(&Value::from(page)));
    }
}
