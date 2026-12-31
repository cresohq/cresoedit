//! Archive drawer shared by the dock and fullscreen agent panel.

use creso_agents::ArchivedChat;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{ActiveTheme, Disableable as _, Sizable, tooltip::Tooltip};
use creso_kit::{
    App, Context, Div, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
};
use jiff::ZonedDateTime;

use super::event_ui::{Asking, RestorePrompt};
use super::session_tab::one_line_capped;
use super::{AgentPanelView, provider_icon};
use creso_chats_client::project::StoreLoadState;
use creso_ui_agents::wording::store_error;
use creso_ui_shared::clock_format::{day_and_time_label as archived_at_label, time_or_day_label};

impl AgentPanelView {
    /// The dock's archive drawer: the chat search field above the archive, or its results.
    pub(super) fn render_archive_drawer(&self, cx: &Context<'_, Self>) -> Div {
        let body = if self.chat_search_active {
            self.render_chat_search_results()
        } else {
            self.render_workspace_archive_list("dock", cx)
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .gap_2()
            .child(self.render_chat_search_field())
            .child(body)
    }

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
            .and_then(|rt| rt.load_error.as_ref())
            .map(|error| {
                let error = store_error(error);
                tr!("agents.archive.could_not_load_chat_archive", error)
            })
            .or_else(|| {
                if runtime.is_some_and(|rt| rt.load_state != StoreLoadState::Loaded) {
                    Some(String::from(tr!("agents.archive.loading_chat_archive")))
                } else {
                    filtered.peek().is_none().then(|| {
                        String::from(tr!("agents.archive.no_archived_chats_in_this_workspace"))
                    })
                }
            });
        let has_rows = status.is_none();
        if let Some(status) = status {
            list = list.child(
                div()
                    .py_3()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(status),
            );
        } else {
            let now = ZonedDateTime::now();
            let twelve_hour = self.state.config.twelve_hour_clock;
            for (index, item) in filtered.enumerate() {
                let restoring = runtime.is_some_and(|rt| rt.restoring_chat(&item.id).is_some());
                let short_time = time_or_day_label(item.updated_at_secs, &now, twelve_hour);
                let archived_at = archived_at_label(item.updated_at_secs, &now, twelve_hour);
                list = list.child(self.render_archive_row(
                    scope,
                    index,
                    item,
                    restoring,
                    (short_time, archived_at),
                    cx,
                ));
            }
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .gap_2()
            .child(self.render_archive_filter_bar(scope, has_rows, cx))
            .child(list)
    }

    fn archive_row_details(item: &ArchivedChat, restoring: bool) -> String {
        if restoring {
            String::from(tr!("agents.archive.restoring_chat"))
        } else if let Some(tool) = item.imported_from {
            tr!(
                "agents.archive.imported_msg",
                tool = tool.display_name(),
                message_count = item.message_count
            )
        } else {
            tr!(
                "agents.archive.msg",
                provider = item.provider.display_name(),
                message_count = item.message_count
            )
        }
    }

    fn render_archive_row(
        &self,
        scope: &'static str,
        index: usize,
        item: &ArchivedChat,
        restoring: bool,
        (short_time, archived_at): (String, String),
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let hover_bg = theme.secondary_hover;
        let chat_id_restore = item.id.clone();
        let chat_id_delete = item.id.clone();
        // Before its agent starts, a restore can be neither stopped nor deleted.
        let stoppable = self.is_restore_connecting(&item.id, cx);
        let details = Self::archive_row_details(item, restoring);
        let imported_badge = item.imported_from.map(|tool| {
            div()
                .flex_shrink_0()
                .px_1()
                .rounded_sm()
                .bg(theme.secondary)
                .text_color(theme.muted_foreground)
                .whitespace_nowrap()
                .child(tool.display_name())
        });
        let title = one_line_capped(&item.title, self.state.config.tooltip_title_chars);
        let tooltip = format!("{title}\n{details}\n{archived_at}");
        // The time gives way to the delete button while the pointer is over the row, so the
        // title keeps its width.
        let row_group = SharedString::from(format!("{scope}-archive-row-{index}"));
        let remove = Button::new((scope, 3000_usize + index))
            .xsmall()
            .ghost()
            .disabled(restoring && !stoppable)
            .label("×")
            .tooltip(if restoring {
                tr!("agents.archive.stop_restoring")
            } else {
                tr!("agents.archive.delete_permanently")
            })
            .on_click(self.workspace_listener(move |this, _, _, cx| {
                cx.stop_propagation();
                if restoring {
                    this.cancel_archive_restore(&chat_id_delete, cx);
                } else {
                    this.delete_archived_chat(&chat_id_delete, cx);
                }
            }));
        let trailing = if restoring { details } else { short_time };
        div()
            .id((scope, 2000_usize + index))
            .group(row_group.clone())
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_0p5()
            .px_1p5()
            .py_0p5()
            .rounded_sm()
            .cursor_pointer()
            .hover(move |row| row.bg(hover_bg))
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .on_click(self.workspace_listener(move |this, _, window, cx| {
                if !restoring {
                    this.restore_archived_chat(&chat_id_restore, window, cx);
                }
            }))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .child(provider_icon(item.provider))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(theme.foreground)
                            .child(item.title.clone()),
                    )
                    .children(imported_badge)
                    .child(
                        div()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .text_color(theme.muted_foreground)
                            .when(!restoring, |time| {
                                time.group_hover(row_group.clone(), Styled::invisible)
                            })
                            .child(trailing),
                    )
                    .child(if restoring {
                        div().flex_shrink_0().child(remove)
                    } else {
                        div()
                            .absolute()
                            .right_0()
                            .invisible()
                            .group_hover(row_group, Styled::visible)
                            .child(remove)
                    }),
            )
            .when(restoring, |row| {
                row.children(self.render_restore_prompt(&item.id, cx))
            })
    }

    /// Whether the agent of a chat that is being restored has started, so it can be stopped.
    pub(super) fn is_restore_connecting(&self, chat_id: &str, cx: &App) -> bool {
        self.runtime(cx)
            .and_then(|project| project.restoring_chat(chat_id))
            .is_some_and(|chat| chat.connecting)
    }

    /// The request the agent of the restoring chat `chat_id` waits for, answerable here
    /// because the chat joins the chat list only once the agent has loaded it.
    pub(super) fn render_restore_prompt(
        &self,
        chat_id: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let chat = self.runtime(cx)?.restoring_chat(chat_id)?;
        let asking = Asking::Restoring(chat_id.to_owned());
        Some(match RestorePrompt::of(chat)? {
            RestorePrompt::Permission(request) => {
                self.render_permission_bar(&asking, request, false, cx)
            }
            RestorePrompt::Plan(plan) => self.render_pending_plan_bar(&asking, plan, cx),
        })
    }

    fn render_archive_filter_bar(
        &self,
        scope: &'static str,
        show_delete_all: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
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
                .child(tr!("agents.archive.all")),
        );

        let archived = self.visible_archived_chats(cx);
        for provider in self.state.chat_profiles(cx).enabled_providers() {
            let active = self.state.archive_filter == Some(provider);
            if !active && !archived.iter().any(|chat| chat.provider == provider) {
                continue;
            }
            filter_pills = filter_pills.child(
                Button::new((scope, 901_usize + provider as usize))
                    .xsmall()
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

        div()
            .flex()
            .flex_row()
            .items_start()
            .justify_between()
            .gap_1()
            .child(filter_pills)
            .when(show_delete_all, |bar| {
                bar.child(Self::render_delete_all_archived_button(scope, cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use jiff::tz::TimeZone;

    use super::*;

    fn zoned(year: i16, month: i8, day: i8, hour: i8, minute: i8) -> Option<ZonedDateTime> {
        date(year, month, day)
            .at(hour, minute, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .ok()
    }

    fn secs(at: &ZonedDateTime) -> u64 {
        at.timestamp().as_second().cast_unsigned()
    }

    #[test]
    fn labels_archive_time_relative_to_today() {
        let Some(now) = zoned(2026, 12, 4, 18, 0) else {
            return;
        };
        let label = |year, month, day, hour, minute| {
            zoned(year, month, day, hour, minute)
                .map_or_else(String::new, |at| archived_at_label(secs(&at), &now, false))
        };
        assert_eq!(label(2026, 12, 4, 14, 32), "Today 14:32");
        assert_eq!(label(2026, 12, 3, 9, 5), "Yesterday 09:05");
        assert_eq!(label(2026, 11, 30, 23, 59), "30 Nov 23:59");
        assert_eq!(label(2025, 12, 31, 8, 0), "31 Dec 2025 08:00");
    }

    #[test]
    fn follows_a_12_hour_clock() {
        let Some(now) = zoned(2026, 12, 4, 18, 0) else {
            return;
        };
        let label = |year, month, day, hour, minute| {
            zoned(year, month, day, hour, minute)
                .map_or_else(String::new, |at| archived_at_label(secs(&at), &now, true))
        };
        assert_eq!(label(2026, 12, 4, 14, 32), "Today 2:32 PM");
        assert_eq!(label(2026, 12, 3, 0, 5), "Yesterday 12:05 AM");
        assert_eq!(label(2025, 12, 31, 8, 0), "31 Dec 2025 8:00 AM");
    }

    #[test]
    fn uses_the_viewer_time_zone_for_the_day_boundary() {
        let Some(now) = date(2026, 12, 4)
            .at(10, 0, 0, 0)
            .to_zoned_datetime(TimeZone::fixed(jiff::tz::offset(2)))
            .ok()
        else {
            return;
        };
        // 2026-12-03 23:30 UTC is already 01:30 on Dec 4 at UTC+2.
        let Some(at) = zoned(2026, 12, 3, 23, 30) else {
            return;
        };
        assert_eq!(archived_at_label(secs(&at), &now, false), "Today 01:30");
    }

    #[test]
    fn out_of_range_timestamps_render_nothing() {
        let Some(now) = zoned(2026, 12, 4, 18, 0) else {
            return;
        };
        assert_eq!(archived_at_label(u64::MAX, &now, true), "");
    }
}
