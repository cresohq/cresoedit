//! What Settings → Providers says about a custom server.

use creso_agents::ServerCheck;

/// Models named in the status line.
const SHOWN_MODELS: usize = 4;

/// What the page knows about a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ServerStatus {
    /// Asking the server; the number tells a newer check from this one.
    Checking(u64),
    Ready(ServerCheck),
    Failed(String),
}

impl ServerStatus {
    /// The status line of the server.
    pub(super) fn describe(&self) -> String {
        match self {
            Self::Checking(_) => String::from("Checking…"),
            Self::Ready(check) if check.models.is_empty() => String::from(
                "Connected, but the server offers no models. Load or download one there.",
            ),
            Self::Ready(check) => {
                let mut names = check
                    .models
                    .iter()
                    .take(SHOWN_MODELS)
                    .map(|model| model.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                let count = check.models.len();
                if count > SHOWN_MODELS {
                    names.push_str(", …");
                }
                let noun = if count == 1 { "model" } else { "models" };
                format!("Connected · {count} {noun}: {names}")
            }
            Self::Failed(message) => message.clone(),
        }
    }

    pub(super) const fn is_failed(&self) -> bool {
        matches!(self, Self::Failed(_))
    }
}

/// Which agents get an account for a server, given whether it has the Responses API.
pub(super) const fn agents_line(responses_api: Option<bool>) -> &'static str {
    match responses_api {
        Some(true) => "Codex, OpenCode, GitHub Copilot, and Qwen Code can use this server.",
        Some(false) => {
            "OpenCode, GitHub Copilot, and Qwen Code can use this server. Codex cannot: it needs the Responses API (/v1/responses), which this server does not have."
        }
        None => {
            "OpenCode, GitHub Copilot, and Qwen Code can use this server, and Codex if it has the Responses API (/v1/responses)."
        }
    }
}

#[cfg(test)]
mod tests {
    use creso_agents::{ServerCheck, ServerModel};

    use super::{ServerStatus, agents_line};

    fn ready(models: &[&str]) -> ServerStatus {
        ServerStatus::Ready(ServerCheck {
            models: models
                .iter()
                .map(|id| ServerModel {
                    id: (*id).to_owned(),
                    context_window: None,
                })
                .collect(),
            responses_api: None,
        })
    }

    #[test]
    fn describes_the_offered_models() {
        assert_eq!(ServerStatus::Checking(1).describe(), "Checking…");
        assert_eq!(
            ready(&["qwen3-4b"]).describe(),
            "Connected · 1 model: qwen3-4b"
        );
        assert_eq!(
            ready(&["a", "b", "c", "d", "e"]).describe(),
            "Connected · 5 models: a, b, c, d, …"
        );
        assert!(ready(&[]).describe().contains("no models"));
        let failed = ServerStatus::Failed(String::from("not reachable"));
        assert_eq!(failed.describe(), "not reachable");
        assert!(failed.is_failed() && !ready(&[]).is_failed());
    }

    #[test]
    fn says_when_codex_cannot_use_the_server() {
        assert!(agents_line(Some(true)).starts_with("Codex, OpenCode"));
        assert!(agents_line(Some(false)).contains("Codex cannot"));
        assert!(agents_line(None).contains("Codex if"));
    }
}
