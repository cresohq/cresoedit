//! Next-message suggestion visibility and single-line preview for the agent composer.

use creso_agents::AgentRunState;
use creso_kit::component::input::TextareaState;
use creso_kit::{Context, Entity, SharedString, Window};

use crate::{AgentPanelView, ChatCopy};

/// Longest preview shown inside the empty message box before capping with `…`.
pub(crate) const MAX_SUGGESTION_PREVIEW_CHARS: usize = 96;

/// Whether the prompt composer currently contains any text, inline tokens, or inline attachments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ComposerFill {
    #[default]
    Empty,
    HasContent,
}

impl ComposerFill {
    pub(crate) fn of(input: &TextareaState) -> Self {
        if input.text().len() == 0 && input.tokens().is_empty() {
            Self::Empty
        } else {
            Self::HasContent
        }
    }

    pub(crate) const fn is_empty(self) -> bool {
        matches!(self, Self::Empty)
    }
}

/// Surrounding UI state that gates whether a chat's next-message suggestion can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SuggestionContext {
    pub(crate) enabled: bool,
    pub(crate) is_read_only: bool,
    pub(crate) dictating: bool,
}

/// The complete suggestion that belongs to `chat` when the chat itself is ready to show one
/// (independent of whether the user has started typing in the message box).
pub(crate) fn eligible_suggestion(chat: &ChatCopy, context: SuggestionContext) -> Option<&str> {
    if !context.enabled
        || context.is_read_only
        || context.dictating
        || chat.run_state != AgentRunState::Idle
        || chat.pending_permission.is_some()
        || chat.pending_plan.is_some()
        || !chat.prompt_queue.is_empty()
        || !chat.pending_steers.is_empty()
        || !chat.attachments.is_empty()
        || !chat.pending_image_pastes.is_empty()
        || chat.send_blocked()
    {
        return None;
    }
    chat.prompt_suggestion
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

/// The complete suggestion currently visible in the composer and ready to accept via `Tab` or
/// click. Returns `None` as soon as the user types or attaches anything.
pub(crate) fn visible_suggestion(
    chat: &ChatCopy,
    context: SuggestionContext,
    fill: ComposerFill,
) -> Option<&str> {
    if !fill.is_empty() {
        return None;
    }
    eligible_suggestion(chat, context)
}

/// Single-line plain-text preview for the empty message box: collapses whitespace and line breaks
/// and caps long suggestions with `…`, while the complete text is inserted on takeover.
pub(crate) fn suggestion_preview(full: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut collapsed = String::new();
    let mut pending_space = false;
    for ch in full.chars() {
        if ch.is_whitespace() {
            pending_space = !collapsed.is_empty();
        } else {
            if pending_space {
                collapsed.push(' ');
                pending_space = false;
            }
            collapsed.push(ch);
        }
    }
    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    let mut cut: String = collapsed
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect();
    let trimmed_len = cut.trim_end().len();
    cut.truncate(trimmed_len);
    cut.push('…');
    cut
}

impl AgentPanelView {
    /// Updates [`Self::composer_fill`] without notifying `AgentPanelView`, so hiding or restoring
    /// the suggestion hint on `prompt_input` edits never rebuilds the cached timeline or tab strip.
    pub(super) fn sync_composer_fill(
        &mut self,
        input: &Entity<TextareaState>,
        cx: &Context<'_, Self>,
    ) {
        self.composer_fill = ComposerFill::of(input.read(cx));
    }

    fn suggestion_context(&self) -> SuggestionContext {
        SuggestionContext {
            enabled: self.state.config.prompt_suggestions.is_shown(),
            is_read_only: self.archive_preview.is_some(),
            dictating: self.speech_ui.status.is_active(),
        }
    }

    pub(super) fn eligible_prompt_suggestion<'a>(&self, session: &'a ChatCopy) -> Option<&'a str> {
        eligible_suggestion(session, self.suggestion_context())
    }

    pub(super) fn visible_prompt_suggestion<'a>(&self, session: &'a ChatCopy) -> Option<&'a str> {
        visible_suggestion(session, self.suggestion_context(), self.composer_fill)
    }

    /// Keeps `prompt_input`'s placeholder aligned with the active chat's eligible suggestion.
    /// Does nothing when the setting is off and no suggestion placeholder is installed.
    pub(super) fn sync_prompt_placeholder(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        let enabled = self.state.config.prompt_suggestions.is_shown();
        if !enabled && self.placeholder_suggestion.is_none() {
            return;
        }
        let language = creso_i18n::Language::active();
        let wanted = enabled
            .then(|| {
                let chat_key = self.active_agent_session_id(cx)?;
                let session = self.runtime(cx)?.chat(chat_key)?;
                self.eligible_prompt_suggestion(session)
            })
            .flatten();
        if wanted == self.placeholder_suggestion.as_deref()
            && (wanted.is_none() || language == self.placeholder_language)
        {
            return;
        }
        let preview = wanted
            .map(|full| SharedString::from(suggestion_preview(full, MAX_SUGGESTION_PREVIEW_CHARS)));
        self.placeholder_suggestion = wanted.map(ToOwned::to_owned);
        self.placeholder_language = language;
        let input = self.state.prompt_input.clone();
        window.defer(cx, move |window, cx| {
            let text = preview.unwrap_or_else(|| {
                SharedString::from(tr!("agents.agent_panel.ask_the_agent_type_for_commands"))
            });
            input.update(cx, |state, cx| state.set_placeholder(text, window, cx));
        });
    }
}

#[cfg(test)]
mod tests;
