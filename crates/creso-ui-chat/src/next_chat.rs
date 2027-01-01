//! The button beside the heading of the chat list: a new chat with the agent used last, so nobody
//! has to go up to the buttons of the single agents.

use creso_agents::ProviderId;
use creso_chats_client::copy::{ChatCopy, ProjectCopy};
use creso_core::clock::unix_millis;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{Icon, Sizable};
use creso_kit::{App, Context, InteractiveElement, IntoElement};

use crate::{AgentPanelState, AgentPanelView};

/// An agent the user started a chat with, and when (milliseconds since the Unix epoch).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Started {
    at_ms: u64,
    provider: ProviderId,
}

impl Started {
    pub(super) fn now(provider: ProviderId) -> Self {
        Self {
            at_ms: unix_millis(),
            provider,
        }
    }

    /// Nothing for a chat of Creso Pilot or a routine: the user did not choose its agent.
    fn of_chat(chat: &ChatCopy) -> Option<Self> {
        (!chat.full_auto).then_some(Self {
            at_ms: chat.opened_at_ms,
            provider: chat.provider,
        })
    }
}

/// The agent of the newest of the `open` chats and the one `remembered` from this window, whose
/// chat may be in the archive by now. Without any, the agent of the newest `archived` chat. Only
/// agents that are `usable` count.
fn last_provider(
    open: impl Iterator<Item = Started>,
    remembered: Option<Started>,
    archived: impl Iterator<Item = Started>,
    usable: impl Fn(ProviderId) -> bool,
) -> Option<ProviderId> {
    let newest = |chats: &mut dyn Iterator<Item = Started>| {
        chats
            .filter(|chat| usable(chat.provider))
            .max_by_key(|chat| chat.at_ms)
    };
    newest(&mut open.chain(remembered))
        .or_else(|| newest(&mut { archived }))
        .map(|chat| chat.provider)
}

impl AgentPanelState {
    /// The agent for the next chat of this project: the one used last, else the default one.
    fn next_chat_provider(&self, project: Option<&ProjectCopy>, cx: &App) -> Option<ProviderId> {
        let profiles = self.chat_profiles(cx);
        let clis = self.place(cx).clis()?;
        let open = project
            .into_iter()
            .flat_map(|it| it.visible_chats(profiles));
        let archived = (project.into_iter())
            .flat_map(|it| it.visible_archived_chats(profiles))
            .filter(|chat| chat.imported_from.is_none())
            .map(|chat| Started {
                at_ms: chat.updated_at_secs.saturating_mul(1000),
                provider: chat.provider,
            });
        let remembered = (self.attached_cwd.as_ref())
            .and_then(|project| self.last_started.get(project))
            .copied();
        last_provider(
            open.filter_map(Started::of_chat),
            remembered,
            archived,
            |provider| profiles.is_provider_enabled(provider) && clis.is_installed(provider),
        )
        .or_else(|| clis.default_chat_provider(profiles))
    }
}

impl AgentPanelView {
    /// Starts a chat with the agent used last; `None` while no agent is turned on.
    pub(super) fn render_next_chat_button(
        &self,
        cx: &Context<'_, Self>,
    ) -> Option<impl IntoElement + use<>> {
        let provider = self.state.next_chat_provider(self.runtime(cx), cx)?;
        Some(
            Button::new("ai-full-rail-new-chat")
                .debug_selector(|| "ai-full-rail-new-chat".into())
                .xsmall()
                .ghost()
                .icon(Icon::new(LucideIcon::Plus).xsmall())
                .tooltip(tr!(
                    "agents.dock.new_chat",
                    provider = provider.display_name()
                ))
                .on_click(self.workspace_listener(move |this, _, window, cx| {
                    this.spawn_agent_session(provider, window, cx);
                })),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{ProviderId, Started, last_provider};
    use ProviderId::{Claude, Codex, Cursor};

    fn chats(of: &[(u64, ProviderId)]) -> impl Iterator<Item = Started> {
        of.iter()
            .map(|&(at_ms, provider)| Started { at_ms, provider })
    }

    #[test]
    fn the_next_chat_uses_the_agent_used_last() {
        type Chats<'a> = &'a [(u64, ProviderId)];
        let cases: [(&str, Chats<'_>, Chats<'_>, Chats<'_>, Option<ProviderId>); 7] = [
            ("no chat", &[], &[], &[], None),
            (
                "newest open",
                &[(2, Codex), (1, Claude)],
                &[],
                &[],
                Some(Codex),
            ),
            (
                "its chat was archived, an older one is open",
                &[(1, Codex)],
                &[(2, Claude)],
                &[(3, Claude)],
                Some(Claude),
            ),
            (
                "the open chat is newer than what this window started",
                &[(3, Codex)],
                &[(2, Claude)],
                &[],
                Some(Codex),
            ),
            (
                "the archive only counts without an open chat",
                &[(1, Codex)],
                &[],
                &[(9, Claude)],
                Some(Codex),
            ),
            (
                "only archived",
                &[],
                &[],
                &[(1, Codex), (2, Claude)],
                Some(Claude),
            ),
            (
                "an agent that is gone",
                &[(2, Cursor), (1, Codex)],
                &[(3, Cursor)],
                &[],
                Some(Codex),
            ),
        ];
        for (name, open, remembered, archived, expected) in cases {
            let remembered = chats(remembered).next();
            let usable = |provider| provider != Cursor;
            let actual = last_provider(chats(open), remembered, chats(archived), usable);
            assert_eq!(actual, expected, "{name}");
        }
    }
}
