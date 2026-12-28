//! Opening a chat search result: an active chat is selected and scrolled to the match; an
//! archived chat is shown read-only in place of the active chat until the user restores it.
//!
//! The archived transcript is read on the background executor when the result is opened and
//! is dropped when the preview closes.

use std::path::Path;

use creso_agents::{AgentError, ArchivedChat, LocalSessionId, StoredChat};
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use creso_kit::{
    Context, Div, FontWeight, ParentElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use super::chat_column::in_column;
use super::chat_search::ChatSearchTarget;
use super::conversation::TimelineView;
use super::state::ARCHIVE_PREVIEW_ID;
use super::{AgentPanelView, AgentSessionState};
use crate::agent_registry::AgentRegistry;
use crate::workspace::CresoWorkspace;

/// An archived chat loaded for reading.
pub(crate) struct ArchivePreview {
    pub(super) entry: ArchivedChat,
    pub(super) session: AgentSessionState,
}

impl AgentPanelView {
    /// The preview's session when `local_id` is the preview.
    pub(super) fn preview_session(&self, local_id: LocalSessionId) -> Option<&AgentSessionState> {
        self.archive_preview
            .as_ref()
            .map(|preview| &preview.session)
            .filter(|session| session.local_id == local_id)
    }

    /// Closes the preview and drops a preview that is still loading.
    pub(crate) fn close_archive_preview(&mut self, cx: &mut Context<'_, Self>) {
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
            .is_some_and(|runtime| runtime.restoring_chats.contains(&entry.id));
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
                    .child(div().flex_shrink_0().text_xs().text_color(muted).child(tr!(
                        "agents.archive_preview.archived_read_only",
                        provider = entry.provider.display_name()
                    ))),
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
        let stoppable = restoring
            && self.state.attached_cwd.as_deref().is_some_and(|cwd| {
                cx.try_global::<AgentRegistry>()
                    .is_some_and(|reg| reg.is_archive_connecting(cwd, &entry.id))
            });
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
    ws: &mut CresoWorkspace,
    target: &ChatSearchTarget,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if target.archived {
        open_archived_chat_preview(ws, &target.chat_id, target.message_index, cx);
        return;
    }
    let Some((local_id, message_count)) = ws
        .agent_runtime(cx)
        .and_then(|runtime| runtime.session_by_chat_id(&target.chat_id))
        .map(|session| (session.local_id, session.messages.len()))
    else {
        ws.set_error(tr!("agents.shared.this_chat_is_no_longer_open"));
        cx.notify();
        return;
    };
    ws.select_agent_session(local_id, window, cx);
    if let Some(index) = target.message_index {
        ws.update_agent_state(cx, |agents| {
            if let Some(ui) = agents.ui_by_chat.get(&target.chat_id) {
                ui.timeline.reveal_message(index, message_count);
            }
        });
    }
}

fn open_archived_chat_preview(
    ws: &mut CresoWorkspace,
    chat_id: &str,
    message_index: Option<usize>,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let cwd = ws.bound_agent_cwd(cx);
    let Some(entry) = ws
        .agent_panel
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
    let request = ws.agent_panel.update(cx, |panel, _| {
        panel.archive_preview_request = panel.archive_preview_request.wrapping_add(1);
        panel.archive_preview_request
    });
    let (load_entry, load_cwd) = (entry.clone(), cwd.clone());
    cx.spawn(async move |this, cx| {
        let loaded = cx
            .background_executor()
            .spawn(async move { load_entry.load_for_workspace(&load_cwd) })
            .await;
        let _ = this.update(cx, |ws, cx| {
            show_archive_preview(ws, &cwd, request, entry, loaded, message_index, cx);
        });
    })
    .detach();
}

fn show_archive_preview(
    ws: &mut CresoWorkspace,
    cwd: &Path,
    request: u64,
    entry: ArchivedChat,
    loaded: Result<StoredChat, AgentError>,
    message_index: Option<usize>,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if ws.bound_agent_cwd(cx) != cwd || ws.agent_panel.read(cx).archive_preview_request != request {
        return;
    }
    let stored = match loaded {
        Ok(stored) => stored,
        Err(err) => {
            ws.set_error(tr!(
                "agents.archive_preview.could_not_open_archived_chat",
                err
            ));
            cx.notify();
            return;
        }
    };
    let session = AgentSessionState::from_stored(ARCHIVE_PREVIEW_ID, stored, false);
    let message_count = session.messages.len();
    ws.agent_panel.update(cx, |panel, cx| {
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
