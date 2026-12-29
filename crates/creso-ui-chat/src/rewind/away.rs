//! A rewind on the computer that has the files. This one only confirms what it does there.

use creso_agents::ChatMessage;
use creso_chats_client::copy::ChatKey;
use creso_chats_client::protocol::{Answer, ChatAction, RewoundPrompt};
use creso_kit::{AsyncApp, Window};
use creso_ui_agents::chats;

use super::{RewindEnd, confirm_rewind};
use crate::{Chat, ChatContext};

impl Chat {
    /// Rewinds a chat of another computer to before `prompt`, which goes on with its text if it
    /// was edited.
    pub(super) fn rewind_there(
        &self,
        chat_key: ChatKey,
        prompt: ChatMessage,
        first_removed: usize,
        edit: bool,
        window: &Window,
        cx: &ChatContext<'_>,
    ) {
        let project = self.bound_agent_cwd(cx);
        let message = prompt.id;
        cx.spawn_in(window, async move |this, cx| {
            let mut action = ChatAction::PreviewRewind { message };
            let (outcome, sent) = loop {
                let answer = AsyncApp::update(cx, |cx| chats::answer_to(chat_key, action, cx));
                let preview = match answer.recv().await {
                    Ok(Ok(Answer::RewindPreview(preview))) => preview,
                    Ok(Ok(Answer::Rewound { result, sent })) => break (Ok(Some(result)), sent),
                    Ok(Err(error)) => break (Err(error.text()), false),
                    Ok(Ok(_)) | Err(_) => return,
                };
                let asked = this.update_in(cx, |chat, window, cx| {
                    let shown = chat.shows_agent_project(&project, cx);
                    shown.then(|| confirm_rewind(&preview, edit, window, cx))
                });
                let Ok(Some(answer)) = asked else {
                    return;
                };
                if !answer.await {
                    return;
                }
                action = ChatAction::Rewind {
                    message,
                    preview,
                    prompt: edit.then(|| RewoundPrompt {
                        text: prompt.text.clone(),
                        attachments: prompt.context_chips.clone(),
                        send: true,
                        keep: false,
                    }),
                };
            };
            let _ = this.update_in(cx, |chat, window, cx| {
                if chat.shows_agent_project(&project, cx) {
                    let end = RewindEnd {
                        prompt,
                        edit,
                        outcome,
                        first_removed,
                    };
                    chat.finish_rewind(chat_key, end, sent, window, cx);
                }
            });
        })
        .detach();
    }
}
