//! "Review with agent": a normal agent chat with the PR as context. When its turn ends, the
//! findings are posted to the PR as one review comment (setting "Post agent reviews to GitHub").

use creso_agents::ProviderId;
use creso_github::{GhCli, ReviewAction, agent_review_body, review_prompt};
use gpui_kit::{App, Context, Window};

use super::view::PullRequestsView;
use crate::agent_registry::{AgentRegistry, ChatStart, TurnEnd};

/// The first prompt of the review chat. Codex runs its native `/review` with the PR as
/// instructions; other providers get the built-in review prompt.
pub(crate) fn review_chat_prompt(
    provider: ProviderId,
    number: u64,
    title: &str,
    base: &str,
    head: &str,
) -> String {
    let prompt = review_prompt(number, title, base, head);
    if provider == ProviderId::Codex {
        format!("/review {prompt}")
    } else {
        prompt
    }
}

impl PullRequestsView {
    /// Starts the review chat and, when enabled, posts its findings once it finishes.
    pub(super) fn review_with_agent(
        &mut self,
        provider: ProviderId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(pr) = self.model.selected_summary().cloned() else {
            return;
        };
        let prompt = review_chat_prompt(provider, pr.number, &pr.title, &pr.base, &pr.head);
        if self.reuse_review_chat(pr.number, provider, &prompt, window, cx) {
            return;
        }
        let title = format!("Review PR #{}", pr.number);
        let created = AgentRegistry::create_chat(
            &self.project,
            provider,
            None,
            ChatStart::default(),
            Some(&prompt),
            Some(title),
            cx,
        );
        let created = match created {
            Ok(created) => created,
            Err(err) => {
                self.model.finish_action(Err(err));
                cx.notify();
                return;
            }
        };
        self.review_chats
            .insert(pr.number, (provider, created.chat_id.clone()));
        self.watch_review(pr.number, provider, created.chat_id.clone(), cx);
        let post = self.posts_reviews(cx);
        self.model.finish_action(Ok(if post {
            format!(
                "{} is reviewing #{}. Its findings will be posted to the PR.",
                provider.display_name(),
                pr.number
            )
        } else {
            format!("{} is reviewing #{}.", provider.display_name(), pr.number)
        }));
        let local_id = created.local_id;
        let _ = self.workspace.update(cx, |ws, cx| {
            crate::workspace::pull_requests::show_agent_chat(ws, local_id, window, cx);
        });
        cx.notify();
    }
}

impl PullRequestsView {
    fn posts_reviews(&self, cx: &App) -> bool {
        self.workspace
            .read_with(cx, |ws, _| ws.config.github_post_agent_reviews)
            .unwrap_or(true)
    }

    /// Posts the findings when the review chat's turn ends (if the setting is on).
    fn watch_review(
        &self,
        number: u64,
        provider: ProviderId,
        chat_id: String,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.posts_reviews(cx) {
            return;
        }
        let Some(gh) = self.gh() else {
            return;
        };
        let view = cx.weak_entity();
        AgentRegistry::watch_turn_end(
            chat_id,
            move |end, cx| post_review(gh, number, provider, end, view, cx),
            cx,
        );
    }

    /// Opens the PR's existing review chat of `provider` instead of starting another one. An
    /// idle chat reviews the PR again; a busy one is only shown. Returns `false` when there is
    /// no such chat (never started, other provider, or archived).
    fn reuse_review_chat(
        &mut self,
        number: u64,
        provider: ProviderId,
        prompt: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some((chat_provider, chat_id)) = self.review_chats.get(&number).cloned() else {
            return false;
        };
        let session = cx
            .try_global::<AgentRegistry>()
            .and_then(|reg| reg.workspace(&self.project))
            .and_then(|rt| rt.session_by_chat_id(&chat_id))
            .map(|s| (s.local_id, s.run_state.is_busy()));
        let Some((local_id, busy)) = session.filter(|_| chat_provider == provider) else {
            self.review_chats.remove(&number);
            return false;
        };
        if busy {
            self.model.finish_action(Ok(format!(
                "{} is still reviewing #{number}.",
                provider.display_name()
            )));
        } else {
            self.watch_review(number, provider, chat_id.clone(), cx);
            AgentRegistry::handle_remote_send_prompt(&self.project, &chat_id, prompt, cx);
            self.model.finish_action(Ok(format!(
                "{} is reviewing #{number} again in the same chat.",
                provider.display_name()
            )));
        }
        let _ = self.workspace.update(cx, |ws, cx| {
            crate::workspace::pull_requests::show_agent_chat(ws, local_id, window, cx);
        });
        cx.notify();
        true
    }
}

fn post_review(
    gh: GhCli,
    number: u64,
    provider: ProviderId,
    end: TurnEnd,
    view: gpui_kit::WeakEntity<PullRequestsView>,
    cx: &mut App,
) {
    if !end.ok || end.final_text.trim().is_empty() {
        let reason = end.error.unwrap_or_else(|| {
            String::from(if end.cancelled {
                "the review was stopped"
            } else {
                "the agent gave no answer"
            })
        });
        let _ = view.update(cx, |view, cx| {
            view.model
                .finish_action(Err(format!("Review of #{number} not posted: {reason}")));
            cx.notify();
        });
        return;
    }
    let body = agent_review_body(provider.display_name(), &end.final_text);
    let task = cx
        .background_executor()
        .spawn(async move { gh.pr_review(number, ReviewAction::Comment, &body) });
    cx.spawn(async move |cx| {
        let result = task.await;
        let _ = view.update(cx, |view, cx| {
            view.model.finish_action(
                result
                    .map(|()| format!("Posted the agent review to #{number}."))
                    .map_err(|err| format!("Could not post the agent review: {err}")),
            );
            cx.notify();
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use creso_agents::ProviderId;

    use super::review_chat_prompt;

    #[test]
    fn codex_uses_its_review_command() {
        let codex = review_chat_prompt(ProviderId::Codex, 3, "T", "main", "x");
        assert!(codex.starts_with("/review Review GitHub pull request #3"));
        let claude = review_chat_prompt(ProviderId::Claude, 3, "T", "main", "x");
        assert!(claude.starts_with("Review GitHub pull request #3"));
    }
}
