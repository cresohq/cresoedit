//! "Delete all" for the chat archive, confirmed in a dialog.

use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::dialog::DialogFooter;
use creso_kit::component::{ActiveTheme as _, Icon, Sizable as _, WindowExt as _};
use creso_kit::{App, Context, IntoElement, ParentElement as _, Styled as _, Window, div};

use super::AgentPanelView;

impl AgentPanelView {
    /// Button that asks to delete every chat currently listed in the archive.
    pub(super) fn render_delete_all_archived_button(
        scope: &'static str,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        Button::new((scope, 950_usize))
            .xsmall()
            .ghost()
            .icon(Icon::new(LucideIcon::Trash).xsmall())
            .accessibility_label(tr!("agents.archive_clear.delete_all"))
            .tooltip(tr!(
                "agents.archive_clear.permanently_delete_the_archived_chats"
            ))
            .on_click(cx.listener(|this, _, window, cx| {
                this.confirm_delete_all_archived(window, cx);
            }))
    }

    /// Ids of the listed archived chats (provider filter applied) that are not being restored.
    fn deletable_archived_chat_ids(&self, cx: &App) -> Vec<String> {
        let restoring = self.runtime(cx).map(|rt| &rt.restoring_chats);
        self.visible_archived_chats(cx)
            .into_iter()
            .filter(|chat| {
                self.state
                    .archive_filter
                    .is_none_or(|provider| chat.provider == provider)
            })
            .filter(|chat| restoring.is_none_or(|ids| !ids.contains(&chat.id)))
            .map(|chat| chat.id.clone())
            .collect()
    }

    fn confirm_delete_all_archived(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let ids = self.deletable_archived_chat_ids(cx);
        if ids.is_empty() {
            return;
        }
        let message = delete_all_message(
            ids.len(),
            self.state
                .archive_filter
                .map(creso_agents::ProviderId::display_name),
        );
        let workspace = self.workspace.clone();
        window.open_dialog(cx, move |dialog, window, cx| {
            let ids = ids.clone();
            let workspace = workspace.clone();
            dialog
                .centered()
                .w((window.rem_size() * 26.0).min(window.viewport_size().width * 0.94))
                .title(tr!("agents.archive_clear.delete_archived_chats"))
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(message.clone()),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("archive-delete-all-cancel")
                                .outline()
                                .label(tr!("common.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("archive-delete-all-confirm")
                                .danger()
                                .label(tr!("agents.archive_clear.delete_all"))
                                .on_click(move |_, window, cx| {
                                    let _ = workspace.update(cx, |workspace, cx| {
                                        workspace.delete_archived_chats(&ids, cx);
                                    });
                                    window.close_dialog(cx);
                                }),
                        ),
                )
        });
    }
}

/// Dialog text naming how many chats go and, when filtered, which provider they belong to.
fn delete_all_message(count: usize, provider: Option<&str>) -> String {
    let chats = tr_n!("agents.archive_clear.archived_chats", count);
    let scope = provider.map_or_else(String::new, |name| tr!("agents.archive_clear.from", name));
    tr!(
        "agents.archive_clear.this_permanently_deletes_in_this",
        chats,
        scope
    )
}

#[cfg(test)]
mod tests {
    use super::delete_all_message;

    #[test]
    fn message_counts_chats_and_names_the_filtered_provider() {
        assert_eq!(
            delete_all_message(1, None),
            "This permanently deletes 1 archived chat in this workspace. This cannot be undone."
        );
        assert_eq!(
            delete_all_message(12, Some("Claude")),
            "This permanently deletes 12 archived chats from Claude in this workspace. This cannot be undone."
        );
    }
}
