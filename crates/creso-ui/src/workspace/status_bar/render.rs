use super::{
    StatusBarView,
    model::{EnvironmentBadge, GitBadges, StatusBarModel, one_line},
};
use crate::{
    color_preview::literal_to_hsla,
    git_panel::SidebarTab,
    workspace::{StatusLevel, StatusNotice},
};
use creso_kit::component::{
    ActiveTheme, Disableable, Icon, IconName, Sizable,
    button::{Button, ButtonVariants},
    tooltip::Tooltip,
};
use creso_kit::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px, rems,
};
use creso_ui_chat::AgentStatusBadge;
impl Render for StatusBarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("status_bar");
        self.model.as_ref().map_or_else(
            || div().into_any_element(),
            |model| self.render_status_bar(model, cx).into_any_element(),
        )
    }
}
impl StatusBarView {
    fn render_status_right_toggles(&self, model: &StatusBarModel, cx: &Context<'_, Self>) -> Div {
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

        if items.settings {
            row = row.child(
                div()
                    .id("status-settings-btn")
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_0p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_surface).text_color(active_text))
                    .on_click(self.listener(|this, _, window, cx| {
                        this.open_settings_modal(window, cx);
                    }))
                    .child(Icon::new(IconName::Settings).small()),
            );
        }

        row
    }

    fn render_status_right_controls(&self, model: &StatusBarModel, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let active_text = theme.foreground;
        let hover_surface = theme.secondary_hover;
        let items = model.items;

        let mut row = div().flex().flex_row().items_center().gap_2p5();

        if items.cursor_position {
            let (line, column) = self.cursor.position.unwrap_or_default();
            let cursor_label = tr!(
                "workspace.status_bar.ln_col",
                line = line + 1,
                column = column + 1
            );
            row = row.child(div().child(cursor_label));
        }
        row = row.children(self.render_status_color_chip(cx));

        if let Some(label) = &model.zoom_label {
            row = row.child(div().child(label.clone()));
        }

        if items.encoding {
            row = row.child(
                div()
                    .id("status-encoding")
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_surface).text_color(active_text))
                    .on_mouse_down(
                        MouseButton::Left,
                        self.listener(|this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.open_encoding_menu(event.position, window, cx);
                        }),
                    )
                    .child(model.encoding.label()),
            );
        }

        if items.line_ending {
            let line_ending_label = model.line_ending.label();
            row = row.child(
                div()
                    .id("status-eol-toggle")
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_surface).text_color(active_text))
                    .on_click(self.listener(|this, _, window, cx| {
                        this.toggle_active_line_ending(window, cx);
                    }))
                    .child(line_ending_label),
            );
        }

        if items.language {
            let language_label = model.language;
            row = row.child(
                div()
                    .id("status-lang-cycle")
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_surface).text_color(active_text))
                    .on_click(self.listener(|this, _, _, cx| {
                        this.cycle_active_language(cx);
                    }))
                    .child(language_label),
            );
        }

        let ai_status_label = match model.agent_badge {
            AgentStatusBadge::Approval(count) => tr!("workspace.status_bar.ai_3", count),
            AgentStatusBadge::Background(count) => tr!("workspace.status_bar.ai_background", count),
            AgentStatusBadge::Working(count) | AgentStatusBadge::Idle(count) if count > 0 => {
                tr!("workspace.status_bar.ai_2", count)
            }
            _ => String::from(tr!("workspace.status_bar.ai")),
        };
        let ai_color = match model.agent_badge {
            AgentStatusBadge::Approval(_) => theme.warning,
            AgentStatusBadge::Working(_) => theme.primary,
            AgentStatusBadge::Background(_) => theme.info,
            AgentStatusBadge::Idle(_) if model.agent_visible => theme.primary,
            AgentStatusBadge::Idle(_) => theme.muted_foreground,
        };
        row = row.child(
            div()
                .id("status-ai-dock-toggle")
                .px_1p5()
                .rounded_sm()
                .cursor_pointer()
                .text_color(ai_color)
                .hover(move |s| s.bg(hover_surface).text_color(active_text))
                .on_click(self.listener(|this, _, window, cx| {
                    this.with_chat(cx, |chat, cx| chat.toggle_agent_dock(window, cx));
                }))
                .child(ai_status_label),
        );

        row.child(self.render_status_right_toggles(model, cx))
    }

    fn with_extension_buttons(
        &self,
        mut left: Div,
        model: &StatusBarModel,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let active_text = theme.foreground;
        for button in &*model.extension_buttons {
            let hover_surface = theme.secondary_hover;
            let addon = button.addon.clone();
            let command = button.command.clone();
            let tip = SharedString::from(button.tooltip.clone());
            left = left.child(
                div()
                    .id(SharedString::from(format!("extension-{addon}.{command}")))
                    .max_w(px(160.))
                    .truncate()
                    .px_1p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_color(active_text)
                    .hover(move |style| style.bg(hover_surface))
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .on_click(self.listener(move |ws, _, window, cx| {
                        ws.run_addon_command(&addon, command.clone(), window, cx);
                    }))
                    .child(button.label.clone()),
            );
        }
        for item in &*model.extension_views {
            let hover_surface = theme.secondary_hover;
            let key = item.key.clone();
            let tip = SharedString::from(item.tooltip.clone());
            left = left.child(
                div()
                    .id(SharedString::from(format!(
                        "extension-view-{}.{}",
                        key.extension, key.view
                    )))
                    .max_w(px(160.))
                    .truncate()
                    .px_1p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_color(active_text)
                    .hover(move |style| style.bg(hover_surface))
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .on_click(self.listener(move |ws, _, _, cx| {
                        crate::workspace::extensions::views::activate_extension_view(
                            ws,
                            key.clone(),
                            None,
                            cx,
                        );
                    }))
                    .child(item.label.clone()),
            );
        }
        left
    }

    fn render_status_bar(
        &self,
        model: &StatusBarModel,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let bar_surface = theme.status_bar;
        let border_color = theme.border;
        let muted_text = theme.muted_foreground;
        let active_text = theme.foreground;

        // The left group takes what the right controls leave and clips anything that still does
        // not fit; inside it the notice gives up its space first, then the path.
        let mut left = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .flex_1()
            .min_w_0()
            .overflow_hidden();

        if let Some(remote) = &model.remote {
            left = left.child(self.render_remote_badge(remote, cx));
        }

        if let Some(away) = &model.away {
            left = left.child(Self::render_away_badge(away, cx));
        }

        if let Some(git_badges) = &model.git {
            left = left.child(self.render_git_badges(git_badges, cx).flex_shrink_0());
        }

        if let Some(environment) = &model.environment {
            left = left.child(self.render_environment_badge(environment, cx));
        }

        left = self.with_extension_buttons(left, model, cx);
        left = left.children(self.render_extension_progress(cx));

        if let Some(identity_label) = &model.identity {
            let hover_surface = cx.theme().secondary_hover;
            left = left.child(
                div()
                    .id("status-git-identity")
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .px_1p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_color(active_text)
                    .hover(move |s| s.bg(hover_surface))
                    .on_click(self.listener(|this, _, window, cx| {
                        this.open_git_profile_picker(window, cx);
                    }))
                    .child(identity_label.clone()),
            );
        }

        if let Some(path) = &model.path {
            left = left.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(active_text)
                    .child(path.clone()),
            );
        }

        if let Some(notice) = &model.notice {
            left = left.child(self.render_notice(notice, cx));
        }

        div()
            .id("workspace-status-bar")
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            // Fill the cached slot: as a cached view the bar is no longer stretched by the
            // workspace's flex column, so without an explicit width it shrinks to its content.
            .w_full()
            .h(rems(1.75))
            .gap_3()
            .px_3()
            .bg(bar_surface)
            .border_t_1()
            .border_color(border_color)
            .text_xs()
            .text_color(muted_text)
            .on_mouse_down(
                MouseButton::Right,
                self.listener(|this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_status_bar_context_menu(event.position, window, cx);
                }),
            )
            .child(left)
            .child(
                self.render_status_right_controls(model, cx)
                    .flex_shrink_0()
                    .whitespace_nowrap(),
            )
    }

    fn render_git_badges(&self, git: &GitBadges, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let active_text = theme.foreground;
        let hover_surface = theme.secondary_hover;
        let warning_color = theme.warning;
        let mut row = div().flex().flex_row().items_center().gap_1().child(
            div()
                .id("status-git-branch")
                .px_1p5()
                .rounded_sm()
                .cursor_pointer()
                .text_color(active_text)
                .hover(move |s| s.bg(hover_surface))
                .on_click(self.listener(|this, _, window, cx| {
                    this.open_branch_switcher(window, cx);
                }))
                .child(format!("⎇ {}", git.branch)),
        );

        if let Some(sync_btn) = &git.sync_button {
            let root_repo_root = git.root.clone();
            row = row.child(
                Button::new("status-git-sync")
                    .xsmall()
                    .ghost()
                    .compact()
                    .loading(git.syncing)
                    .disabled(sync_btn.disabled)
                    .label(sync_btn.label.clone())
                    .tooltip(sync_btn.tooltip.clone())
                    .on_click(self.listener(move |this, _, window, cx| {
                        this.trigger_git_sync(root_repo_root.clone(), None, false, window, cx);
                    })),
            );
            if git.syncing {
                let cancel_root = git.root.clone();
                row = row.child(
                    Button::new("status-git-sync-cancel")
                        .xsmall()
                        .ghost()
                        .compact()
                        .label("✕")
                        .tooltip(tr!("common.cancel"))
                        .on_click(self.listener(move |this, _, _, cx| {
                            this.cancel_git_remote_operation(&cancel_root, cx);
                        })),
                );
            }
        }

        let change_count = git.changes;
        if change_count > 0 {
            row = row.child(
                div()
                    .id("status-git-changes")
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_color(warning_color)
                    .hover(move |s| s.bg(hover_surface))
                    .on_click(self.listener(|this, _, window, cx| {
                        this.config.sidebar_visible = true;
                        this.sidebar_tab = SidebarTab::Git;
                        this.refresh_git_async(window, cx);
                        cx.notify();
                    }))
                    .child(format!("±{change_count}")),
            );
        }

        row
    }
    /// Active environment (color and name) that opens the environment menu; Production is
    /// drawn on a danger background so it is hard to miss.
    fn render_environment_badge(
        &self,
        environment: &EnvironmentBadge,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let hover_surface = theme.secondary_hover;
        let badge = div()
            .id("status-environment")
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .px_1p5()
            .rounded_sm()
            .cursor_pointer()
            .whitespace_nowrap()
            .tooltip(|window, cx| {
                Tooltip::new(tr!(
                    "workspace.status_bar.environment_for_new_terminals_and"
                ))
                .build(window, cx)
            })
            .on_mouse_down(
                MouseButton::Left,
                self.listener(|ws, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    crate::environments::open_environment_menu(ws, event.position, window, cx);
                }),
            );
        match &environment.name {
            Some(name) if environment.production => badge
                .bg(theme.danger)
                .text_color(theme.danger_foreground)
                .child(format!("⚠ {name}")),
            Some(name) => badge
                .text_color(theme.foreground)
                .hover(move |s| s.bg(hover_surface))
                .child(
                    div()
                        .size(px(8.0))
                        .rounded_full()
                        .bg(crate::environments::env_color(&environment.color)),
                )
                .child(name.clone()),
            None => badge
                .hover(move |s| s.bg(hover_surface))
                .child(tr!("workspace.status_bar.no_environment")),
        }
    }

    pub(crate) fn render_status_color_chip(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let (doc_id, lit) = self.cursor.color.as_ref()?;
        let doc_id = *doc_id;
        let color = literal_to_hsla(lit);
        let border = cx.theme().border;
        let hover_surface = cx.theme().secondary_hover;
        Some(
            div()
                .id(("status-color-chip", doc_id.raw()))
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px_1()
                .rounded_sm()
                .cursor_pointer()
                .hover(move |s| s.bg(hover_surface))
                .on_click(self.listener(move |this, _, window, cx| {
                    this.open_color_picker_at_cursor(doc_id, window, cx);
                }))
                .child(
                    div()
                        .w(px(12.0))
                        .h(px(12.0))
                        .rounded_sm()
                        .border_1()
                        .border_color(border)
                        .bg(color),
                )
                .child(div().text_xs().child({
                    let [red, green, blue, _] = lit.rgba;
                    format!("#{red:02X}{green:02X}{blue:02X}")
                }))
                .into_any_element(),
        )
    }
}

impl StatusBarView {
    /// The notice on one line, ending in "…" when it does not fit, with the full message (all
    /// lines) in a tooltip. It only takes the room the rest of the bar leaves (`flex_1` starts
    /// from zero), so it shrinks before anything else; a crash or `config.toml` link stays right
    /// next to the text.
    fn render_notice(&self, notice: &StatusNotice, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let color = match notice.level {
            StatusLevel::Info
            | StatusLevel::DisplayLost
            | StatusLevel::BinaryHint(_)
            | StatusLevel::LanguageHint(_) => theme.muted_foreground,
            StatusLevel::Error | StatusLevel::Crash | StatusLevel::Config => theme.danger,
        };
        let full = SharedString::from(notice.message.clone());
        let row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .id("status-notice")
                    .min_w_0()
                    .truncate()
                    .text_color(color)
                    .tooltip(move |window, cx| {
                        Tooltip::new(full.clone())
                            .max_w(rems(32.))
                            .build(window, cx)
                    })
                    .child(one_line(&notice.message)),
            );
        match notice.level {
            StatusLevel::Crash => row.child(
                div()
                    .flex_shrink_0()
                    .child(crate::bug_report::crash_link(theme.foreground, cx)),
            ),
            StatusLevel::Config => {
                let hover = theme.secondary_hover;
                row.child(
                    div()
                        .id("open-config-file")
                        .flex_shrink_0()
                        .px_1p5()
                        .rounded_sm()
                        .text_color(theme.foreground)
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .on_click(self.listener(|this, _, window, cx| {
                            this.open_settings_file(window, cx);
                        }))
                        .child(tr!("workspace.status_bar.open_config_toml")),
                )
            }
            StatusLevel::BinaryHint(extension) => row
                .child(
                    Self::notice_link("show-hint-extension", extension.link_label(), cx).on_click(
                        self.listener(move |ws, _, window, cx| {
                            crate::workspace::custom_editor::binary::show_extension(
                                ws, extension, window, cx,
                            );
                        }),
                    ),
                )
                .child(
                    Self::notice_link("dismiss-binary-hint", tr!("common.dismiss"), cx).on_click(
                        self.listener(|ws, _, _, cx| {
                            crate::workspace::custom_editor::binary::dismiss_notice(ws, cx);
                        }),
                    ),
                ),
            StatusLevel::LanguageHint(language) => row.child(
                Self::notice_link(
                    "show-language-extension",
                    tr!("workspace.status_bar.show_in_extensions"),
                    cx,
                )
                .on_click(self.listener(move |ws, _, window, cx| {
                    crate::workspace::formatting::show_language_extension(ws, language, window, cx);
                })),
            ),
            StatusLevel::Info | StatusLevel::DisplayLost | StatusLevel::Error => row,
        }
    }

    /// A small clickable label after the notice text.
    fn notice_link(
        id: &'static str,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> creso_kit::Stateful<Div> {
        let theme = cx.theme();
        let hover = theme.secondary_hover;
        div()
            .id(id)
            .flex_shrink_0()
            .px_1p5()
            .rounded_sm()
            .text_color(theme.foreground)
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .child(label)
    }
}
