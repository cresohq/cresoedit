//! Letting an agent write a commit message.

use std::path::PathBuf;

use creso_chats_client::ephemeral::{EphemeralFailure, EphemeralRequest, EphemeralResult};
use creso_chats_client::words::ChatError;
use creso_kit::{Context, Window};
use creso_ui_agents::chats;

use super::CresoWorkspace;
use crate::git_panel::AiCommitGenState;

/// Soft cap for the diff embedded in the commit-message agent prompt.
const AI_COMMIT_DIFF_MAX_CHARS: usize = 8_000;

impl CresoWorkspace {
    pub(crate) fn git_generate_commit_message_async(
        &mut self,
        repo_root: PathBuf,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(repo) = self.git_repo_for_root(&repo_root) else {
            self.set_error(tr!("git.git_profiles.no_git_repository_in_this_project"));
            cx.notify();
            return;
        };
        let Some(provider) = self.chat().resolve_commit_message_provider(cx) else {
            self.set_error(tr!(
                "git.git_profiles.no_agent_available_for_commit_messages"
            ));
            cx.notify();
            return;
        };
        if self.git.ai_commit_gen.is_busy() {
            self.set_info(tr!("git.git_profiles.commit_message_generation_already"));
            cx.notify();
            return;
        }

        self.git.ai_commit_gen = AiCommitGenState::CollectingDiff;
        self.git.ai_commit_gen_repo = Some(repo_root);
        self.set_info(tr!(
            "git.git_profiles.generating_commit_message_with",
            provider = provider.display_name()
        ));
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let diff_result = cx
                .background_executor()
                .spawn(async move { repo.commit_message_diff(AI_COMMIT_DIFF_MAX_CHARS) })
                .await;

            let _ = this.update(cx, |ws, cx| match diff_result {
                Ok(diff) if diff.trim().is_empty() => {
                    ws.git.ai_commit_gen = AiCommitGenState::Idle;
                    ws.git.ai_commit_gen_repo = None;
                    ws.set_error(tr!("git.git_profiles.no_changes_to_summarize_for_a"));
                    cx.notify();
                }
                Ok(diff) => {
                    let prompt = format!(
                        "Write a concise git commit message for the following diff. \
                         The diff below is complete — do not use tools, read other files, \
                         or explore the repository. Reply with ONLY the commit message text \
                         (optional body), no quotes, no markdown fences, no explanation.\n\n{diff}"
                    );
                    let request = EphemeralRequest {
                        provider,
                        model: None,
                        title: tr!("git.git_profiles.commit_message").to_owned(),
                        prompt,
                    };
                    let project = ws.chat().bound_agent_cwd(cx);
                    let workspace = cx.weak_entity();
                    let request = chats::ask_once(
                        project,
                        ws.window_id,
                        request,
                        cx,
                        move |request, result, cx| {
                            let _ = workspace.update(cx, |ws, cx| {
                                ws.commit_message_answered(request, result, cx);
                            });
                        },
                    );
                    ws.git.ai_commit_gen = AiCommitGenState::Running(request);
                    ws.set_info(tr!(
                        "git.git_profiles.generating_commit_message_with",
                        provider = provider.display_name()
                    ));
                    cx.notify();
                }
                Err(err) => {
                    ws.git.ai_commit_gen = AiCommitGenState::Idle;
                    ws.git.ai_commit_gen_repo = None;
                    ws.set_error(tr!("git.git_profiles.failed_to_collect_diff", err));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The agent answered the request with this number, or could not start.
    fn commit_message_answered(
        &mut self,
        request: u64,
        result: Result<EphemeralResult, ChatError>,
        cx: &mut Context<'_, Self>,
    ) {
        // The window shows another project by now.
        if self.git.ai_commit_gen.request() != Some(request) {
            return;
        }
        self.git.ai_commit_gen = AiCommitGenState::Idle;
        let target_repo = self.git.ai_commit_gen_repo.take();
        match result {
            Err(err) => self.set_error(err.text()),
            Ok(Ok(text)) => {
                let message = text.map(|text| clean_commit_message(&text));
                if let Some(message) = message.filter(|message| !message.is_empty()) {
                    self.git.pending_ai_commit_text = Some((target_repo, message));
                    self.set_info(tr!("agents.event_ui.ai_commit_message_ready"));
                } else {
                    self.set_error(tr!(
                        "agents.event_ui.agent_returned_an_empty_commit_message"
                    ));
                }
            }
            Ok(Err(EphemeralFailure::Error(err))) => {
                self.set_error(tr!(
                    "agents.event_ui.commit_message_agent_failed",
                    err = err.text()
                ));
            }
            Ok(Err(EphemeralFailure::Exited)) => {
                self.set_error(tr!("agents.event_ui.commit_message_agent_exited_before"));
            }
        }
        cx.notify();
    }
}

/// Trims whitespace and removes an outer Markdown fence from an agent's commit message.
fn clean_commit_message(raw: &str) -> String {
    let mut text = raw.trim().to_owned();
    if let Some(rest) = text.strip_prefix("```") {
        text = rest
            .trim_start_matches(|c: char| c.is_ascii_alphanumeric())
            .trim_start_matches('\n')
            .to_owned();
        if let Some(idx) = text.rfind("```") {
            text.truncate(idx);
        }
    }
    text.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::clean_commit_message;

    #[test]
    fn trims_commit_message_and_removes_a_markdown_fence() {
        assert_eq!(
            clean_commit_message("  Keep chat state\n"),
            "Keep chat state"
        );
        assert_eq!(
            clean_commit_message("```text\nKeep chat state\n\nExplain the transition\n```"),
            "Keep chat state\n\nExplain the transition"
        );
        assert_eq!(clean_commit_message("```\n```"), "");
    }
}
