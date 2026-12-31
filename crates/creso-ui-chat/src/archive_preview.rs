//! Opening a chat search result: an active chat is selected and scrolled to the match; an
//! archived chat is shown read-only in place of the active chat until the user restores it.
//!
//! The archived transcript is read on the background executor when the result is opened and
//! is dropped when the preview closes.

use creso_chats_client::copy::ChatKey;
use std::path::Path;

use async_channel::RecvError;

use creso_agents::ArchivedChat;
use creso_chats_client::protocol::{Answer, Command};
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use creso_kit::{
    Context, Div, FontWeight, ParentElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use super::chat_column::in_column;
use super::chat_search::ChatSearchTarget;
use super::conversation::TimelineView;
use super::{AgentPanelView, ChatCopy};
use crate::{Chat, ChatContext};
use creso_ui_agents::chats::{self, Answered};

/// An archived chat loaded for reading.
pub(crate) struct ArchivePreview {
    pub(super) entry: ArchivedChat,
    pub(super) session: ChatCopy,
}

impl AgentPanelView {
    /// The preview's session when `chat_key` is the preview.
    pub(super) fn preview_session(&self, chat_key: ChatKey) -> Option<&ChatCopy> {
        self.archive_preview
            .as_ref()
            .map(|preview| &preview.session)
            .filter(|session| session.chat_key == chat_key)
    }

    /// Closes the preview and drops a preview that is still loading.
    pub fn close_archive_preview(&mut self, cx: &mut Context<'_, Self>) {
        self.archive_preview_request = self.archive_preview_request.wrapping_add(1);
        if let Some(preview) = self.archive_preview.take() {
            // Its stop button is gone with it.
            if let Some(ui) = self.state.ui_by_chat.get_mut(&preview.session.chat_id) {
                ui.reading = None;
            }
            cx.notify();
        }
    }

    /// The archived chat's messages under a bar that says it is read-only, with Restore.
    pub(super) fn render_archive_preview(
        &self,
        preview: &ArchivePreview,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let entry = &preview.entry;
        let restoring = self
            .runtime(cx)
            .is_some_and(|runtime| runtime.restoring_chat(&entry.id).is_some());
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_1p5()
            .pb_1p5()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .min_w(px(0.0))
                    .child(Icon::new(LucideIcon::Inbox).xsmall().text_color(muted))
                    .child(
                        div()
                            .min_w(px(0.0))
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .truncate()
                            .child(entry.title.clone()),
                    )
                    .child(div().flex_shrink_0().text_xs().text_color(muted).child(
                        entry.imported_from.map_or_else(
                            || {
                                tr!(
                                    "agents.archive_preview.archived_read_only",
                                    provider = entry.provider.display_name()
                                )
                            },
                            |tool| {
                                tr!(
                                    "agents.archive_preview.imported_read_only",
                                    tool = tool.display_name()
                                )
                            },
                        ),
                    )),
            )
            .child(self.render_archive_preview_actions(entry, restoring, cx));
        let column = self.chat_column();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .min_w(px(0.0))
            .gap_2()
            .child(in_column(column, header))
            // The timeline view renders the preview while one is open.
            .child(self.timeline_view.clone().cached(TimelineView::slot_style()))
            .children(
                restoring
                    .then(|| self.render_restore_prompt(&entry.id, cx))
                    .flatten()
                    .map(|prompt| in_column(column, prompt)),
            )
    }

    /// Restore, Stop (once the restore's agent runs), and Close for the preview's header.
    fn render_archive_preview_actions(
        &self,
        entry: &ArchivedChat,
        restoring: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let chat_id = entry.id.clone();
        let stoppable = self.is_restore_connecting(&entry.id, cx);
        div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .child(
                Button::new("archive-preview-restore")
                    .xsmall()
                    .primary()
                    .label(if restoring {
                        tr!("agents.archive_preview.restoring")
                    } else {
                        tr!("agents.archive_preview.restore")
                    })
                    .tooltip(tr!(
                        "agents.archive_preview.restore_this_chat_and_continue_it"
                    ))
                    .disabled(restoring)
                    .on_click(self.workspace_listener(move |ws, _, window, cx| {
                        ws.restore_archived_chat(&chat_id, window, cx);
                    })),
            )
            .when(stoppable, |buttons| {
                let chat_id = entry.id.clone();
                buttons.child(
                    Button::new("archive-preview-stop-restore")
                        .xsmall()
                        .ghost()
                        .label(tr!("agents.archive_preview.stop"))
                        .tooltip(tr!(
                            "agents.archive_preview.stop_restoring_the_chat_stays_archived"
                        ))
                        .on_click(self.workspace_listener(move |ws, _, _, cx| {
                            ws.cancel_archive_restore(&chat_id, cx);
                        })),
                )
            })
            .child(
                Button::new("archive-preview-close")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::X).xsmall())
                    .tooltip(tr!("common.close"))
                    .on_click(cx.listener(|panel, _, _, cx| {
                        panel.close_archive_preview(cx);
                    })),
            )
    }
}

/// Opens a search result: selects an active chat at the match, or shows an archived one
/// read-only.
pub(crate) fn open_chat_search_hit(
    ws: &mut Chat,
    target: &ChatSearchTarget,
    window: &mut Window,
    cx: &mut ChatContext<'_>,
) {
    if target.archived {
        open_archived_chat_preview(ws, &target.chat_id, target.message_index, cx);
        return;
    }
    let Some((chat_key, message_count)) = ws
        .agent_runtime(cx)
        .and_then(|runtime| runtime.chat_by_id(&target.chat_id))
        .map(|session| (session.chat_key, session.message_count()))
    else {
        ws.set_error(tr!("agents.shared.this_chat_is_no_longer_open"));
        cx.notify();
        return;
    };
    ws.select_agent_session(chat_key, window, cx);
    if let Some(index) = target.message_index {
        ws.update_agent_state(cx, |agents| {
            if let Some(ui) = agents.ui_by_chat.get(&target.chat_id) {
                ui.timeline.reveal_message(index, message_count);
            }
        });
    }
}

fn open_archived_chat_preview(
    ws: &mut Chat,
    chat_id: &str,
    message_index: Option<usize>,
    cx: &mut ChatContext<'_>,
) {
    let cwd = ws.bound_agent_cwd(cx);
    let Some(entry) = ws
        .panel()
        .read(cx)
        .visible_archived_chats(cx)
        .into_iter()
        .find(|chat| chat.id == chat_id)
        .cloned()
    else {
        ws.set_error(tr!("agents.shared.archived_chat_not_found"));
        cx.notify();
        return;
    };
    let request = ws.panel().update(cx, |panel, _| {
        panel.archive_preview_request = panel.archive_preview_request.wrapping_add(1);
        panel.archive_preview_request
    });
    let load_entry = entry.clone();
    let there = ws.is_away(cx).then(|| Command::Transcripts {
        project: cwd.clone(),
        chats: vec![entry.id.clone()],
    });
    cx.spawn(async move |this, cx| {
        let loaded = if let Some(command) = there {
            let answer = cx.update(|cx| chats::answer(command, cx)).recv().await;
            answered_chat(load_entry, answer)
        } else {
            let load = async move { load_entry.load() };
            let loaded = cx.background_executor().spawn(load).await;
            loaded
                .map(|saved| ChatCopy::preview(saved.chat))
                .map_err(|error| error.to_string())
        };
        let _ = this.update(cx, |ws, cx| {
            show_archive_preview(ws, &cwd, request, entry, loaded, message_index, cx);
        });
    })
    .detach();
}

/// An archived chat as the other computer, which has it, answered.
fn answered_chat(
    entry: ArchivedChat,
    answer: Result<Answered, RecvError>,
) -> Result<ChatCopy, String> {
    let not_found = || String::from(tr!("agents.shared.archived_chat_not_found"));
    let transcripts = match answer {
        Ok(Ok(Answer::Transcripts(transcripts))) => transcripts,
        Ok(Err(error)) => return Err(error.text()),
        Ok(Ok(_)) | Err(_) => return Err(not_found()),
    };
    let mut transcripts = transcripts.into_iter();
    let transcript = transcripts.find(|transcript| transcript.chat_id == entry.id);
    let transcript = transcript.ok_or_else(not_found)?;
    Ok(ChatCopy::archived(entry, transcript.messages))
}

fn show_archive_preview(
    ws: &mut Chat,
    cwd: &Path,
    request: u64,
    entry: ArchivedChat,
    loaded: Result<ChatCopy, String>,
    message_index: Option<usize>,
    cx: &mut ChatContext<'_>,
) {
    if ws.bound_agent_cwd(cx) != cwd || ws.panel().read(cx).archive_preview_request != request {
        return;
    }
    let session = match loaded {
        Ok(session) => session,
        Err(err) => {
            ws.set_error(tr!(
                "agents.archive_preview.could_not_open_archived_chat",
                err
            ));
            cx.notify();
            return;
        }
    };
    let message_count = session.messages.len();
    ws.panel().update(cx, |panel, cx| {
        let ui = panel.state.ui_for_chat_mut(&entry.id);
        match message_index {
            Some(index) => ui.timeline.reveal_message(index, message_count),
            None => ui.pin_timeline_to_bottom(),
        }
        panel.archive_preview = Some(ArchivePreview { entry, session });
        panel.state.show_archive_drawer = false;
        panel.show_chat_stage(cx);
        cx.notify();
    });
    cx.notify();
}
