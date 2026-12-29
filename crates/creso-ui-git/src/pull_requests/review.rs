//! "Review with agent": a normal agent chat with the PR as context. When its turn ends, the
//! findings are posted to the PR as one review comment (setting "Post agent reviews to GitHub").

use creso_agents::ProviderId;
use creso_github::{GhCli, ReviewAction, agent_review_body, review_prompt};
use creso_kit::{App, Context, Window};

use super::host::{PullRequestChat, ReviewTurnEnd};
use super::model::PrKey;
use super::view::PullRequestsView;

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
        let key = PrKey::new(self.project.clone(), pr.number);
        let prompt = review_chat_prompt(provider, pr.number, &pr.title, &pr.base, &pr.head);
        if self.reuse_review_chat(&key, provider, &prompt, window, cx) {
            return;
        }
        let title = tr!("git.review.review_pr", number = pr.number);
        let view = cx.weak_entity();
        let handle = window.window_handle();
        self.host.clone().start_chat(
            PullRequestChat {
                project: &key.project.clone(),
                worktree: None,
                provider,
                prompt,
                title,
            },
            Box::new(move |started, cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = view.update(cx, |view, cx| {
                        view.review_started(key, provider, started, window, cx);
                    });
                });
            }),
            cx,
        );
    }

    fn review_started(
        &mut self,
        key: PrKey,
        provider: ProviderId,
        started: Result<String, String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let chat_id = match started {
            Ok(chat_id) => chat_id,
            Err(err) => {
                if self.model.set_notice_for(&key, Err(err)) {
                    cx.notify();
                }
                return;
            }
        };
        self.review_chats
            .insert(key.clone(), (provider, chat_id.clone()));
        self.watch_review(key.clone(), provider, chat_id.clone(), cx);
        let post = self.host.posts_reviews(cx);
        let _ = self.model.set_notice_for(
            &key,
            Ok(if post {
                tr!(
                    "git.review.is_reviewing_its_findings_will_be",
                    provider = provider.display_name(),
                    number = key.number
                )
            } else {
                tr!(
                    "git.review.is_reviewing",
                    provider = provider.display_name(),
                    number = key.number
                )
            }),
        );
        self.host.show_chat(&chat_id, window, cx);
        cx.notify();
    }
}

impl PullRequestsView {
    /// Posts the findings when the review chat's turn ends (if the setting is on).
    fn watch_review(
        &self,
        target: PrKey,
        provider: ProviderId,
        chat_id: String,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.host.posts_reviews(cx) {
            return;
        }
        let Some(gh) = self.gh() else {
            return;
        };
        let view = cx.weak_entity();
        let project = target.project.clone();
        self.host.watch_turn_end(
            &project,
            chat_id,
            Box::new(move |end, cx| post_review(gh, target, provider, end, view, cx)),
            cx,
        );
    }

    /// Opens the PR's existing review chat of `provider` instead of starting another one. An
    /// idle chat reviews the PR again; a busy one is only shown. Returns `false` when there is
    /// no such chat (never started, other provider, or archived).
    fn reuse_review_chat(
        &mut self,
        key: &PrKey,
        provider: ProviderId,
        prompt: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some((chat_provider, chat_id)) = self.review_chats.get(key).cloned() else {
            return false;
        };
        let busy = self.host.is_busy(&key.project, &chat_id, cx);
        let Some(busy) = busy.filter(|_| chat_provider == provider) else {
            self.review_chats.remove(key);
            return false;
        };
        if busy {
            let _ = self.model.set_notice_for(
                key,
                Ok(tr!(
                    "git.review.is_still_reviewing",
                    provider = provider.display_name(),
                    number = key.number
                )),
            );
        } else {
            self.watch_review(key.clone(), provider, chat_id.clone(), cx);
            self.host.send_prompt(&key.project, &chat_id, prompt, cx);
            let _ = self.model.set_notice_for(
                key,
                Ok(tr!(
                    "git.review.is_reviewing_again_in_the_same",
                    provider = provider.display_name(),
                    number = key.number
                )),
            );
        }
        self.host.show_chat(&chat_id, window, cx);
        cx.notify();
        true
    }
}

fn post_review(
    gh: GhCli,
    target: PrKey,
    provider: ProviderId,
    end: ReviewTurnEnd,
    view: creso_kit::WeakEntity<PullRequestsView>,
    cx: &mut App,
) {
    let number = target.number;
    if !end.ok || end.final_text.trim().is_empty() {
        let reason = end.error.unwrap_or_else(|| {
            String::from(if end.cancelled {
                tr!("git.review.the_review_was_stopped")
            } else {
                tr!("git.review.the_agent_gave_no_answer")
            })
        });
        let _ = view.update(cx, |view, cx| {
            if view.model.set_notice_for(
                &target,
                Err(tr!("git.review.review_of_not_posted", number, reason)),
            ) {
                cx.notify();
            }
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
            if view.model.set_notice_for(
                &target,
                result
                    .map(|()| tr!("git.review.posted_the_agent_review_to", number))
                    .map_err(|err| tr!("git.review.could_not_post_the_agent_review", err)),
            ) {
                cx.notify();
            }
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
