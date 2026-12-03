//! Archive drawer shared by the dock and fullscreen agent panel.

use creso_agents::ArchivedChat;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable as _, Sizable};
use gpui_kit::{
    Context, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div, px,
};

use super::{AgentPanelView, provider_icon};
use crate::agent_registry::StoreLoadState;

impl AgentPanelView {
    /// Renders the archive list with provider filters and actions for each chat.
    pub(crate) fn render_workspace_archive_list(
        &self,
        scope: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let runtime = self.runtime(cx);
        let mut list = div()
            .id((scope, 1000_usize))
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .gap_1();

        let entries = self.visible_archived_chats(cx);
        let mut filtered = entries
            .iter()
            .copied()
            .filter(|item| {
                self.state
                    .archive_filter
                    .is_none_or(|provider| item.provider == provider)
            })
            .peekable();

        let status = runtime
            .and_then(|rt| rt.chat_store.load_error())
            .map(|error| format!("Could not load chat archive: {error}"))
            .or_else(|| {
                if runtime.is_some_and(|rt| rt.load_state != StoreLoadState::Loaded) {
                    Some(String::from("Loading chat archive…"))
                } else {
                    filtered
                        .peek()
                        .is_none()
                        .then(|| String::from("No archived chats in this workspace yet."))
                }
            });
        if let Some(status) = status {
            list = list.child(
                div()
                    .py_3()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(status),
            );
        } else {
            for (index, item) in filtered.enumerate() {
                let restoring = runtime.is_some_and(|rt| rt.restoring_chats.contains(&item.id));
                list = list.child(self.render_archive_row(scope, index, item, restoring, cx));
            }
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .gap_2()
            .child(self.render_archive_filter_bar(scope, cx))
            .child(list)
    }

    fn render_archive_row(
        &self,
        scope: &'static str,
        index: usize,
        item: &ArchivedChat,
        restoring: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let hover_bg = theme.secondary_hover;
        let chat_id_restore = item.id.clone();
        let chat_id_delete = item.id.clone();
        let subtitle = if restoring {
            String::from("Restoring chat…")
        } else {
            format!(
                "{} · {} msg",
                item.provider.display_name(),
                item.message_count
            )
        };
        div()
            .id((scope, 2000_usize + index))
            .flex()
            .flex_col()
            .gap_0p5()
            .px_2()
            .py_1p5()
            .rounded_sm()
            .bg(theme.secondary.opacity(0.5))
            .cursor_pointer()
            .hover(move |row| row.bg(hover_bg))
            .on_click(self.workspace_listener(move |this, _, window, cx| {
                if !restoring {
                    this.restore_archived_chat(&chat_id_restore, window, cx);
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(item.title.clone()),
                    )
                    .child(
                        Button::new((scope, 3000_usize + index))
                            .xsmall()
                            .ghost()
                            .disabled(restoring)
                            .label("×")
                            .tooltip("Delete permanently")
                            .on_click(self.workspace_listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.delete_archived_chat(&chat_id_delete, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(subtitle),
            )
    }

    fn render_archive_filter_bar(&self, scope: &'static str, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let all_active = self.state.archive_filter.is_none();

        let mut filter_pills = div().flex().flex_row().flex_wrap().gap_1().child(
            div()
                .id((scope, 900_usize))
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .text_xs()
                .cursor_pointer()
                .bg(if all_active {
                    theme.primary
                } else {
                    theme.secondary.opacity(0.6)
                })
                .text_color(if all_active {
                    theme.primary_foreground
                } else {
                    muted
                })
                .on_click(self.workspace_listener(|this, _, _, cx| {
                    this.update_agent_state(cx, |agents| agents.archive_filter = None);
                    cx.notify();
                }))
                .child("All"),
        );

        for provider in self.state.profiles.enabled_providers() {
            let active = self.state.archive_filter == Some(provider);
            filter_pills = filter_pills.child(
                Button::new((scope, 901_usize + provider as usize))
                    .small()
                    .ghost()
                    .bg(if active {
                        theme.primary.opacity(0.2)
                    } else {
                        theme.secondary.opacity(0.6)
                    })
                    .child(provider_icon(provider))
                    .tooltip(provider.display_name())
                    .on_click(self.workspace_listener(move |this, _, _, cx| {
                        this.update_agent_state(cx, |agents| {
                            agents.archive_filter = Some(provider);
                        });
                        cx.notify();
                    })),
            );
        }

        filter_pills
    }
}
