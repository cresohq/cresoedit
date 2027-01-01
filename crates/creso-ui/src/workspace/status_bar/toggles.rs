//! Switches at the right edge of the status bar.

use super::{StatusBarView, model::StatusBarModel};
use creso_kit::assets::IconName;
use creso_kit::component::{ActiveTheme, Icon, Sizable, tooltip::Tooltip};
use creso_kit::{
    Context, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div, prelude::FluentBuilder as _,
};
use creso_ui_shared::count_badge::count_badge as update_badge;

impl StatusBarView {
    pub(super) fn render_status_right_toggles(
        &self,
        model: &StatusBarModel,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let active_text = theme.foreground;
        let hover_surface = theme.secondary_hover;
        let items = model.items;

        let mut row = div().flex().flex_row().items_center().gap_2();

        if items.autosave {
            row = row.child(
                div()
                    .id("status-autosave-toggle")
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_surface).text_color(active_text))
                    .on_click(self.listener(|this, _, window, cx| {
                        this.toggle_autosave(window, cx);
                    }))
                    .child(if model.autosave {
                        tr!("workspace.status_bar.auto_on")
                    } else {
                        tr!("workspace.status_bar.auto_off")
                    }),
            );
        }

        if items.soft_wrap {
            let wrap_label = model.wrap_label;
            row = row.child(
                div()
                    .id("status-wrap-toggle")
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_surface).text_color(active_text))
                    .on_click(self.listener(|this, _, window, cx| {
                        this.toggle_soft_wrap(window, cx);
                    }))
                    .child(wrap_label),
            );
        }

        if items.file_display {
            let labels = tr!(
                "workspace.status_bar.labels",
                file_display = creso_i18n::library_text(model.file_display.display_name())
            );
            row = row.child(
                div()
                    .id("status-file-display-toggle")
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_surface).text_color(active_text))
                    .on_click(self.listener(|this, _, _, cx| {
                        this.toggle_file_display(cx);
                    }))
                    .child(labels),
            );
        }

        if let Some(theme_name) = &model.theme_name {
            row = row.child(
                div()
                    .id("status-theme-picker")
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_surface).text_color(active_text))
                    .on_click(self.listener(|this, _, window, cx| {
                        this.open_theme_picker(window, cx);
                    }))
                    .child(theme_name.clone()),
            );
        }

        if let Some(chat) = model.chat_fullscreen {
            row = row.child(self.workspace_view_switch(chat, cx));
        }

        if items.settings {
            row = row.child(self.settings_gear(model.extension_updates, cx));
        }

        row
    }

    /// Opens Settings; a number says how many extension updates wait there.
    fn settings_gear(&self, updates: usize, cx: &Context<'_, Self>) -> impl IntoElement + use<> {
        let active_text = cx.theme().foreground;
        let hover_surface = cx.theme().secondary_hover;
        div()
            .id("status-settings-btn")
            .debug_selector(|| "status-settings-btn".into())
            .flex()
            .items_center()
            .justify_center()
            .gap_0p5()
            .p_0p5()
            .rounded_sm()
            .cursor_pointer()
            .hover(move |s| s.bg(hover_surface).text_color(active_text))
            .on_click(self.listener(|this, _, window, cx| {
                this.open_settings_modal(window, cx);
            }))
            .child(Icon::new(IconName::Settings).small())
            .when(updates > 0, |gear| {
                gear.child(update_badge(updates, cx))
                    .tooltip(move |window, cx| {
                        Tooltip::new(tr_n!(
                            "extensions.update_all.extension_updates_available",
                            updates
                        ))
                        .build(window, cx)
                    })
            })
    }

    fn workspace_view_switch(&self, chat: bool, cx: &Context<'_, Self>) -> impl IntoElement {
        let active_text = cx.theme().foreground;
        let hover_surface = cx.theme().secondary_hover;
        div()
            .id("status-workspace-view")
            .debug_selector(|| "status-workspace-view".into())
            .px_1()
            .rounded_sm()
            .cursor_pointer()
            .hover(move |s| s.bg(hover_surface).text_color(active_text))
            .tooltip(move |window, cx| {
                Tooltip::new(crate::actions::shortcut_text(if chat {
                    tr_template!("workspace.status_bar.switch_full")
                } else {
                    tr_template!("workspace.status_bar.switch_simple")
                }))
                .build(window, cx)
            })
            .on_click(self.listener(|ws, _, window, cx| {
                ws.with_chat(cx, |chat, cx| chat.switch_workspace_view(window, cx));
            }))
            .flex()
            .items_center()
            .gap_1()
            .child(
                Icon::new(if chat {
                    IconName::MessageSquare
                } else {
                    IconName::FileCode
                })
                .xsmall(),
            )
            .child(if chat {
                tr!("workspace.status_bar.simple_mode")
            } else {
                tr!("workspace.status_bar.full_mode")
            })
    }
}
