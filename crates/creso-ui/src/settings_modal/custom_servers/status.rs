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
            Self::Checking(_) => String::from(tr!("settings.shared.checking")),
            Self::Ready(check) if check.models.is_empty() => {
                String::from(tr!("settings.status.connected_but_the_server_offers_no"))
            }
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
                tr_n!("settings.status.connected", count, names)
            }
            Self::Failed(message) => message.clone(),
        }
    }

    pub(super) const fn is_failed(&self) -> bool {
        matches!(self, Self::Failed(_))
    }
}

/// Which agents get an account for a server and why the others do not, given whether it has the
/// Responses API and the Anthropic Messages API.
pub(super) fn agents_line(responses_api: Option<bool>, messages_api: Option<bool>) -> String {
    let needs = [
        (
            "Codex",
            responses_api,
            tr!("settings.status.the_responses_api_v1_responses"),
        ),
        (
            "Claude Code",
            messages_api,
            tr!("settings.status.the_anthropic_messages_api_v1_messages"),
        ),
    ];
    let mut able: Vec<&str> = needs
        .iter()
        .filter(|(_, api, _)| *api == Some(true))
        .map(|(agent, ..)| *agent)
        .collect();
    able.extend(["OpenCode", "GitHub Copilot"]);
    let can = tr!(
        "settings.status.and_qwen_code_can_use_this",
        able = able.join(", ")
    );
    let others = needs
        .into_iter()
        .filter_map(|(agent, api, name)| match api {
            Some(true) => None,
            Some(false) => Some(tr!(
                "settings.status.cannot_it_needs_which_this_server",
                agent,
                name
            )),
            None => Some(tr!("settings.status.can_if_it_has", agent, name)),
        });
    std::iter::once(can)
        .chain(others)
        .collect::<Vec<_>>()
        .join(" ")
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
            messages_api: None,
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
    fn says_which_agents_cannot_use_the_server_and_why() {
        assert_eq!(
            agents_line(Some(true), Some(true)),
            "Codex, Claude Code, OpenCode, GitHub Copilot, and Qwen Code can use this server."
        );
        let neither = agents_line(Some(false), Some(false));
        assert!(neither.starts_with("OpenCode, GitHub Copilot, and Qwen Code can"));
        assert!(neither.contains("Codex cannot: it needs the Responses API (/v1/responses)"));
        assert!(neither.contains("Claude Code cannot: it needs the Anthropic Messages API"));
        let unknown = agents_line(Some(true), None);
        assert!(unknown.starts_with("Codex, OpenCode"));
        assert!(unknown.contains("Claude Code can if it has the Anthropic Messages API"));
    }
}
