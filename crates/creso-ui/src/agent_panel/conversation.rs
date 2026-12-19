//! Conversation UI shared by the Agent Dock and fullscreen view.

use crate::agent_panel::AgentPanelView;
mod approval_control;
mod attachments;
mod background;
mod changed_files;
mod chip_preview_dialog;
mod composer;
mod delegation;
mod dormant_options;
mod example_prompts;
mod formatting;
mod markdown;
mod messages;
mod permission;
mod plans;
mod providers;
mod queue;
mod scheduled;
mod subagent_strip;
mod subagents;
mod timeline;
mod tools;
mod usage_limit;
mod user_markdown;

pub(super) use background::background_accent;
pub(super) use changed_files::ChatFileStatsCache;
pub(super) use dormant_options::{PickerChoices, PickerResolutionInput, resolve_picker_choices};
pub(crate) use markdown::{linkify_markdown_urls, open_agent_markdown_link};
pub(super) use timeline::{Timeline, TimelineView};

use self::formatting::chat_profile_chip_label;
use crate::agent_panel::AgentSessionRef;
use crate::agent_panel::dock::session_status_color;
use crate::selectable_markdown::selectable_markdown_view;
use crate::split_view::{DraggedEditorTab, DraggedSidebarFiles};
use std::time::SystemTime;

use creso_agents::{AgentRunState, ProviderId, UsageSnapshot, is_workspace_trust_error};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
};
use gpui_kit::{
    Context, Div, ExternalPaths, InteractiveElement, IntoElement, ParentElement, Styled, div, px,
};
use jiff::tz::TimeZone;

impl AgentPanelView {
    /// Renders one complete interactive agent conversation with drag-and-drop file attachment.
    pub(crate) fn render_agent_conversation(
        &self,
        session: AgentSessionRef<'_>,
        compact: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        render_span!("render_agent_conversation");
        let connecting_prompt_id = session.connecting_prompt().map(|prompt| prompt.id);
        let queued_count =
            session.state.prompt_queue.len() - usize::from(connecting_prompt_id.is_some());
        let mut root = div()
            .id(("agent-conv-dropzone", session.state.local_id))
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .min_w(px(0.0))
            .gap_2()
            // Out of the flow: only here so its ticks redraw the time labels below.
            .child(div().absolute().child(self.clock.clone()))
            .on_drop::<DraggedSidebarFiles>(self.workspace_listener(
                |this, drag: &DraggedSidebarFiles, window, cx| {
                    this.attach_dropped_paths_to_agent(drag.paths.to_vec(), window, cx);
                },
            ))
            .on_drop::<DraggedEditorTab>(self.workspace_listener(
                |this, drag: &DraggedEditorTab, window, cx| {
                    this.attach_dropped_tab_to_agent(drag.doc_id, window, cx);
                },
            ))
            .on_drop::<ExternalPaths>(self.workspace_listener(
                |this, paths: &ExternalPaths, window, cx| {
                    this.attach_dropped_paths_to_agent(paths.paths().to_vec(), window, cx);
                },
            ))
            .child(self.render_session_meta_strip(session, queued_count, cx))
            .children(session.state.target.as_ref().map(|t|self.target_bar(session.state,t)))
            // The timeline view renders the active chat, which is the one shown here.
            .child(self.timeline_view.clone().cached(TimelineView::slot_style()));

        if let Some(pending) = &session.state.usage_limit_continue {
            root = root.child(self.render_usage_limit_continue_banner(session, pending, cx));
        } else if let Some(error_msg) = &session.state.last_error {
            root = root.child(self.render_session_error_banner(session, error_msg, cx));
        }
        if let Some(perm) = &session.state.pending_permission {
            root = root.child(self.render_permission_bar(session.state.local_id, perm, true, cx));
        }
        if let Some(plan) = &session.state.pending_plan {
            root = root.child(self.render_pending_plan_bar(session.state.local_id, plan, cx));
        }
        if queued_count > 0 {
            root = root.child(self.render_prompt_queue_strip(
                session,
                connecting_prompt_id,
                queued_count,
                cx,
            ));
        }
        if !session.state.scheduled_prompts.is_empty() && self.state.config.planned_messages_enabled
        {
            root = root.child(self.render_scheduled_prompt_strip(session, cx));
        }
        if let Some(subagents) = subagent_strip::render_active_subagents_strip(session, cx) {
            root = root.child(subagents);
        }
        if let Some(background) = self.render_background_work_strip(session, cx) {
            root = root.child(background);
        }
        if let Some(changed_files) = self.render_changed_files_strip(session, cx) {
            root = root.child(changed_files);
        }

        if let Some(examples) = self.render_example_prompts(session) {
            root = root.child(examples);
        }
        root = root.child(self.render_session_composer(session, cx));

        if let Some(footer) = self.render_usage_footer(session, compact, cx) {
            root = root.child(footer);
        }

        root
    }

    fn render_session_meta_strip(
        &self,
        session: AgentSessionRef<'_>,
        queued_count: usize,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let background_label = (session.state.run_state == AgentRunState::Idle)
            .then(|| {
                background::background_status_label(
                    &session.state.background,
                    SystemTime::now(),
                    &TimeZone::system(),
                )
            })
            .flatten();
        let usage_limit_label = session.state.usage_limit_continue.as_ref().map(|pending| {
            usage_limit::usage_limit_status_label(pending, &jiff::ZonedDateTime::now())
        });
        let base_state_label = usage_limit_label.unwrap_or_else(|| {
            match (session.state.run_state, session.state.elapsed_label()) {
                (AgentRunState::Idle, _) if let Some(label) = background_label => label,
                (AgentRunState::Working, Some(elapsed)) => format!("Working · {elapsed}"),
                (AgentRunState::Connecting, Some(elapsed)) => format!("Connecting · {elapsed}"),
                (AgentRunState::WaitingForApproval, Some(elapsed)) => {
                    format!("Approval · {elapsed}")
                }
                (AgentRunState::Idle, Some(elapsed)) => format!("Ready · {elapsed}"),
                (AgentRunState::Idle, None) => String::from("Ready"),
                (AgentRunState::Connecting, None) => String::from("Connecting…"),
                (AgentRunState::Working, None) => String::from("Working…"),
                (AgentRunState::WaitingForApproval, None) => String::from("Approval Needed"),
                (AgentRunState::Error, _) => String::from("Error"),
            }
        });
        let state_label = if queued_count == 0 {
            base_state_label
        } else {
            format!("{base_state_label} · {queued_count} queued")
        };

        div()
            .flex()
            .flex_row()
            .flex_wrap()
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
                    .child(
                        div()
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded_full()
                            .bg(session_status_color(session.state, cx)),
                    )
                    .child(self.render_session_provider_control(session, cx))
                    .child(div().text_xs().text_color(muted).child(state_label))
                    .children(
                        crate::extension_mcp::chat_label(
                            &session.state.mcp.labels,
                            session.state.mcp_changed,
                        )
                        .map(|label| div().text_xs().text_color(muted).child(label)),
                    )
                    .children(self.render_delegation_switch(session, cx)),
            )
            .child(self.render_session_account_control(session))
    }

    fn render_session_account_control(&self, session: AgentSessionRef<'_>) -> impl IntoElement {
        let provider = session.state.provider;
        let local_id = session.state.local_id;
        // Prefer the user-assigned profile name over the signed-in email in chat chrome.
        let mut account_text = chat_profile_chip_label(
            &session.state.profile_label,
            session.state.account_label.as_deref(),
        );
        // Whether the chat runs on the stored key, when its account can.
        let api_key_mode = self.chat_api_key_mode(session);
        if let Some(uses_api_key) = api_key_mode {
            account_text.push_str(super::api_key_choice::chip_mode_suffix(uses_api_key));
        }

        if self.state.profiles.has_profile_choice(provider) {
            let profiles: Vec<(String, String)> = self
                .state
                .profiles
                .profiles_for(provider)
                .into_iter()
                .map(|p| {
                    (
                        p.id.clone(),
                        chat_profile_chip_label(&p.label, p.account_hint.as_deref()),
                    )
                })
                .collect();
            let active_id = session.state.profile_id.clone().unwrap_or_default();
            let workspace = self.workspace.clone();
            Button::new(("session-account-menu", local_id))
                .xsmall()
                .ghost()
                .label(format!("{account_text} ▾"))
                .dropdown_menu(move |mut menu, _, cx| {
                    for (prof_id, prof_label) in &profiles {
                        let pid = prof_id.clone();
                        let ws = workspace.clone();
                        menu = menu.item(
                            PopupMenuItem::new(prof_label.clone())
                                .checked(*prof_id == active_id)
                                .on_click(move |_, _window, cx| {
                                    let _ = ws.update(cx, |this, cx| {
                                        this.switch_session_account(local_id, &pid, cx);
                                    });
                                }),
                        );
                    }
                    if let Some(uses_api_key) = api_key_mode {
                        menu = super::api_key_choice::add_menu_items(
                            menu.separator(),
                            uses_api_key,
                            local_id,
                            &workspace,
                            cx,
                        );
                    }
                    let ws = workspace.clone();
                    menu.separator()
                        .item(PopupMenuItem::new("Manage Accounts…").on_click(
                            move |_, window, cx| {
                                let _ = ws.update(cx, |this, cx| {
                                    this.open_provider_settings(window, cx);
                                    this.expand_provider(provider, window, cx);
                                });
                            },
                        ))
                })
                .into_any_element()
        } else if provider.terminal_login_hint().is_some() {
            Button::new(("session-provider-settings", local_id))
                .xsmall()
                .ghost()
                .label("Provider Setup…")
                .on_click(self.workspace_listener(move |this, _, window, cx| {
                    this.open_provider_settings(window, cx);
                    this.expand_provider(provider, window, cx);
                }))
                .into_any_element()
        } else {
            Button::new(("session-agy-switch-account", local_id))
                .xsmall()
                .ghost()
                .label("Switch Account")
                .on_click(self.workspace_listener(move |this, _, window, cx| {
                    this.trigger_agent_account_login(provider, None, window, cx);
                }))
                .into_any_element()
        }
    }

    /// Whether `session` runs on the stored API key, or `None` when its account cannot.
    fn chat_api_key_mode(&self, session: AgentSessionRef<'_>) -> Option<bool> {
        let state = session.state;
        let profile = state
            .profile_id
            .as_deref()
            .and_then(|id| self.state.profiles.profile_by_id(id))?;
        let cwd = state
            .target
            .as_ref()
            .and_then(|target| target.location().ok())
            .unwrap_or(&state.cwd);
        super::api_key_choice::offers_api_key(profile, cwd).then(|| state.uses_api_key(profile))
    }

    /// Compact, unobtrusive 1-line limits & token footer rendered directly beneath the composer.
    fn render_usage_footer(
        &self,
        session: AgentSessionRef<'_>,
        compact: bool,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let local_id = session.state.local_id;
        let usage = &session.state.usage;

        let total_num = usage.total_tokens();
        let has_tokens = total_num > 0 || usage.context_fill_percent().is_some();
        let has_limits = !usage.quota_windows.is_empty();
        if !has_tokens && !has_limits && !session.state.provider.supports_quota() {
            return None;
        }

        let mut left = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_2()
            .min_w(px(0.0));

        for win in &usage.quota_windows {
            let dot_color = if win.used_percent >= 90.0 {
                theme.danger
            } else if win.used_percent >= 70.0 {
                theme.warning
            } else {
                theme.success
            };
            let reset_part = win
                .format_reset_countdown()
                .map_or_else(String::new, |r| format!(" ({r})"));
            let label = format!("{} {:.0}%{reset_part}", win.short_label(), win.used_percent);
            left = left.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(muted)
                    .child(div().w(px(5.0)).h(px(5.0)).rounded_full().bg(dot_color))
                    .child(label),
            );
        }

        if has_tokens {
            let total = UsageSnapshot::format_tokens(total_num);
            let ctx_suffix = usage
                .context_fill_percent()
                .map_or_else(String::new, |pct| format!(" · {pct:.0}% ctx"));
            let token_text = if compact || (usage.input_tokens == 0 && usage.output_tokens == 0) {
                format!("{total} tok{ctx_suffix}")
            } else {
                format!(
                    "{total} tok ({}/{}) {ctx_suffix}",
                    UsageSnapshot::format_tokens(usage.input_tokens),
                    UsageSnapshot::format_tokens(usage.output_tokens)
                )
            };
            left = left.child(div().text_xs().text_color(muted).child(token_text));
        } else if !has_limits && let Some(plan) = &usage.plan_label {
            left = left.child(div().text_xs().text_color(muted).child(plan.clone()));
        }

        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_1()
            .px_1()
            .child(left);

        if session.state.provider.supports_quota() {
            row = row.child(
                Button::new(("session-refresh-usage", local_id))
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::RefreshCw).xsmall())
                    .tooltip("Refresh usage & limits")
                    .on_click(self.workspace_listener(move |_this, _, _, cx| {
                        crate::agent_registry::AgentRegistry::refresh_usage(local_id, cx);
                        cx.notify();
                    })),
            );
        }

        Some(row)
    }

    fn render_session_error_banner(
        &self,
        session: AgentSessionRef<'_>,
        error_msg: &str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let provider = session.state.provider;
        let terminal_login = provider.terminal_login_hint().is_some();
        let profile_id = session.state.profile_id.clone();
        let trust_needed = provider == ProviderId::Cursor && is_workspace_trust_error(error_msg);
        let local_id = session.state.local_id;
        let session_cwd = session.state.cwd.clone();
        let ws = self.workspace.clone();
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .min_w(px(0.0))
            .px_2p5()
            .py_2()
            .rounded_md()
            .bg(theme.danger.opacity(0.14))
            .child(
                div()
                    .min_w(px(0.0))
                    .text_xs()
                    .text_color(theme.foreground)
                    .child(selectable_markdown_view(
                        ("session-err-md", session.state.local_id),
                        linkify_markdown_urls(error_msg),
                        &ws,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap_1()
                    .child(if trust_needed {
                        Button::new(("session-err-trust-btn", session.state.local_id))
                            .xsmall()
                            .label("Trust Workspace")
                            .on_click(self.workspace_listener(move |this, _, _window, cx| {
                                this.trust_agent_workspace(local_id, session_cwd.clone(), cx);
                            }))
                    } else {
                        Button::new(("session-err-login-btn", session.state.local_id))
                            .xsmall()
                            .label(if terminal_login {
                                "Provider Setup…"
                            } else if provider.supports_isolated_profiles() {
                                "Manage Accounts…"
                            } else {
                                "Sign In"
                            })
                            .on_click(self.workspace_listener(move |this, _, window, cx| {
                                if terminal_login || provider.supports_isolated_profiles() {
                                    this.open_provider_settings(window, cx);
                                    this.expand_provider(provider, window, cx);
                                } else {
                                    this.trigger_agent_account_login(
                                        provider,
                                        profile_id.as_deref(),
                                        window,
                                        cx,
                                    );
                                }
                            }))
                    }),
            )
    }
}
