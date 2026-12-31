//! Conversation UI shared by the Agent Dock and fullscreen view.

use crate::AgentPanelView;
use crate::Chat;
use crate::event_ui::Asking;
use creso_ui_agents::targets;
mod approval_control;
mod attachments;
mod background;
mod changed_files;
mod chat_tip;
mod chip_preview_dialog;
mod composer;
mod delegation;
mod dictation;
mod dormant_options;
mod formatting;
mod markdown;
mod message_header;
mod messages;
mod option_controls;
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
mod usage_menu;
mod user_markdown;

pub(super) use background::background_accent;
pub use changed_files::ChatDiffOpenMode;
pub(super) use changed_files::ChatFileStatsCache;
pub(super) use chat_tip::{ShownTip, start_empty_chat};
pub(super) use dormant_options::{PickerChoices, PickerResolutionInput, resolve_picker_choices};
pub(crate) use markdown::{linkify_markdown_urls, open_agent_markdown_link};
pub(super) use timeline::{Timeline, TimelineView};

use self::formatting::chat_profile_chip_label;
pub(crate) use self::formatting::format_queue_preview;
use crate::AgentSessionRef;
use crate::chat_column::in_column;
use crate::config::ReadAloudButton;
use crate::selectable_markdown::selectable_markdown_view;
use crate::session_tab::session_status_color;
use creso_ui_shared::drag::{DraggedEditorTab, DraggedSidebarFiles};
use std::time::{Instant, SystemTime};

use crate::labels::format_elapsed;

use creso_agents::{AgentRunState, ProviderId, is_workspace_trust_error};
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
};
use creso_kit::{
    Context, Div, ExternalPaths, InteractiveElement, IntoElement, ParentElement, Styled, div, px,
};
use jiff::tz::TimeZone;

impl AgentPanelView {
    /// Renders one complete interactive agent conversation with drag-and-drop file attachment.
    pub(crate) fn render_agent_conversation(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        render_span!("render_agent_conversation");
        let connecting_prompt_id = session.connecting_prompt().map(|prompt| prompt.id);
        let queued_count =
            session.state.prompt_queue.len() - usize::from(connecting_prompt_id.is_some());
        let column = self.chat_column();
        let mut root = div()
            .id(("agent-conv-dropzone", session.state.chat_key.number()))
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
            .child(in_column(
                column,
                self.render_session_meta_strip(session, queued_count, cx),
            ))
            .children(
                session
                    .state
                    .target
                    .as_ref()
                    .map(|t| {
                        let review = targets::has_review(session.state.chat_key, cx);
                        in_column(column, self.target_bar(session.state, t, review))
                    }),
            )
            // The timeline view renders the active chat, which is the one shown here.
            .child(self.timeline_view.clone().cached(TimelineView::slot_style()));

        if let Some(pending) = &session.state.usage_limit_continue {
            root = root.child(in_column(
                column,
                self.render_usage_limit_continue_banner(session, pending, cx),
            ));
        } else if let Some(error_msg) = &session.state.last_error {
            root = root.child(in_column(
                column,
                self.render_session_error_banner(session, &error_msg.text(), cx),
            ));
        }
        if let Some(perm) = &session.state.pending_permission {
            root = root.child(in_column(
                column,
                self.render_permission_bar(&Asking::Open(session.state.chat_key), perm, true, cx),
            ));
        }
        if let Some(plan) = &session.state.pending_plan {
            root = root.child(in_column(
                column,
                self.render_pending_plan_bar(&Asking::Open(session.state.chat_key), plan, cx),
            ));
        }
        if let Some(notices) = self.render_chat_notices(session, cx) {
            root = root.child(in_column(column, notices));
        }
        if queued_count > 0 {
            root = root.child(in_column(
                column,
                self.render_prompt_queue_strip(session, connecting_prompt_id, queued_count, cx),
            ));
        }
        let plans_messages = self.plans_messages(cx);
        if !session.state.scheduled_prompts.is_empty() && plans_messages {
            root = root.child(in_column(
                column,
                self.render_scheduled_prompt_strip(session, cx),
            ));
        }
        if let Some(subagents) = subagent_strip::render_active_subagents_strip(session, cx) {
            root = root.child(in_column(column, subagents));
        }
        if let Some(background) = self.render_background_work_strip(session, cx) {
            root = root.child(in_column(column, background));
        }
        if let Some(row) = self.render_changed_files_and_read_row(session, cx) {
            root = root.child(in_column(column, row));
        }

        if let Some(tip) = self.render_chat_tip(session, cx) {
            root = root.child(in_column(column, tip));
        }
        if let Some(reading) = self.render_reading_strip(session, cx) {
            root = root.child(in_column(column, reading));
        }
        root.child(in_column(column, self.render_session_composer(session, cx)))
    }

    fn render_changed_files_and_read_row(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let changed_files = self.render_changed_files_strip(session, cx);
        let quick_read = self.render_quick_read_button(session, cx);
        match (changed_files, quick_read) {
            (Some(changed_files), Some(quick_read)) => Some(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_1p5()
                    .child(changed_files.flex_1())
                    .child(quick_read),
            ),
            (Some(changed_files), None) => Some(changed_files),
            (None, Some(quick_read)) => {
                Some(div().flex().flex_row().justify_end().child(quick_read))
            }
            (None, None) => None,
        }
    }

    fn render_quick_read_button(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        if self.state.config.read_aloud != ReadAloudButton::Play
            || session.ui.reading.is_some()
            || !crate::read_aloud::has_finished_reply(&session.state.messages)
        {
            return None;
        }
        let chat_key = session.state.chat_key;
        let theme = cx.theme();
        Some(
            div()
                .flex_shrink_0()
                .rounded_full()
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary.opacity(0.35))
                .p_0p5()
                .child(
                    Button::new(("floating-read-aloud-btn", chat_key.number()))
                        .debug_selector(|| String::from("floating-read-aloud-btn"))
                        .small()
                        .ghost()
                        .rounded_full()
                        .icon(Icon::new(LucideIcon::Volume2).small())
                        .tooltip(tr!("agents.read_aloud.read_aloud"))
                        .accessibility_label(tr!("agents.read_aloud.read_aloud"))
                        .on_click(self.workspace_listener(move |this, _, window, cx| {
                            crate::read_aloud::read_floating(this, chat_key, window, cx);
                        })),
                ),
        )
    }

    fn render_reading_strip(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let reading = session.ui.reading.as_ref()?;
        let theme = cx.theme();
        let chat_key = session.state.chat_key;
        let playing = reading.is_playing();
        let only_answer = reading.only_answer;
        let status = if !playing {
            tr!("agents.read_aloud.paused")
        } else if only_answer && reading.has_earlier_notes {
            tr!("agents.read_aloud.reading_summary")
        } else {
            tr!("agents.read_aloud.reading_the_reply_aloud")
        };
        let mut right = div().flex().flex_row().items_center().gap_1();
        if reading.has_earlier_notes {
            let next_only_answer = !only_answer;
            let toggle_label = if only_answer {
                tr!("agents.read_aloud.read_full_reply")
            } else {
                tr!("agents.read_aloud.read_summary_only")
            };
            right = right.child(
                Button::new(("reading-strip-mode-btn", chat_key.number()))
                    .xsmall()
                    .ghost()
                    .label(toggle_label)
                    .on_click(self.workspace_listener(move |this, _, window, cx| {
                        crate::read_aloud::set_only_answer(
                            this,
                            chat_key,
                            next_only_answer,
                            window,
                            cx,
                        );
                    })),
            );
        }
        let (play_icon, play_label) = if playing {
            (LucideIcon::Pause, tr!("agents.read_aloud.pause_reading"))
        } else {
            (LucideIcon::Play, tr!("agents.read_aloud.resume_reading"))
        };
        right = right
            .child(
                Button::new(("reading-strip-play-btn", chat_key.number()))
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(play_icon).xsmall())
                    .tooltip(play_label)
                    .accessibility_label(play_label)
                    .on_click(self.workspace_listener(move |this, _, window, cx| {
                        if playing {
                            crate::read_aloud::pause(this, chat_key, cx);
                        } else {
                            crate::read_aloud::resume(this, chat_key, window, cx);
                        }
                    })),
            )
            .child(
                Button::new(("reading-strip-stop-btn", chat_key.number()))
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::X).xsmall())
                    .tooltip(tr!("agents.read_aloud.stop_reading"))
                    .accessibility_label(tr!("agents.read_aloud.stop_reading"))
                    .on_click(self.workspace_listener(move |this, _, _, cx| {
                        crate::read_aloud::stop(this, chat_key, cx);
                    })),
            );
        Some(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .px_2p5()
                .py_1()
                .rounded_md()
                .bg(theme.secondary.opacity(0.6))
                .border_1()
                .border_color(theme.border)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Icon::new(LucideIcon::Volume2)
                                .xsmall()
                                .text_color(if playing {
                                    theme.primary
                                } else {
                                    theme.muted_foreground
                                }),
                        )
                        .child(div().text_xs().text_color(theme.foreground).child(status)),
                )
                .child(right),
        )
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
        let elapsed = session
            .state
            .turn_duration(Instant::now())
            .map(format_elapsed);
        let base_state_label =
            usage_limit_label.unwrap_or_else(|| match (session.state.run_state, elapsed) {
                (AgentRunState::Idle, _) if let Some(label) = background_label => label,
                (AgentRunState::Working, Some(elapsed)) => {
                    tr!("agents.conversation.working_2", elapsed)
                }
                (AgentRunState::Connecting, Some(elapsed)) => {
                    tr!("agents.conversation.connecting_2", elapsed)
                }
                (AgentRunState::WaitingForApproval, Some(elapsed)) => {
                    tr!("agents.conversation.approval", elapsed)
                }
                (AgentRunState::Idle, Some(elapsed)) => tr!("agents.conversation.ready_2", elapsed),
                (AgentRunState::Idle, None) => String::from(tr!("agents.shared.ready")),
                (AgentRunState::Connecting, None) => String::from(tr!("agents.shared.connecting")),
                (AgentRunState::Working, None) => String::from(tr!("agents.shared.working")),
                (AgentRunState::WaitingForApproval, None) => {
                    String::from(tr!("agents.conversation.approval_needed"))
                }
                (AgentRunState::Error, _) => String::from(tr!("agents.shared.error")),
            });
        let state_label = if queued_count == 0 {
            base_state_label
        } else {
            tr!("agents.conversation.queued", base_state_label, queued_count)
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
                        self::formatting::chat_label(
                            &session.state.mcp.labels,
                            session.state.mcp_changed,
                        )
                        .map(|label| div().text_xs().text_color(muted).child(label)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .children(self.render_delegation_switch(session, cx))
                    .child(self.render_session_account_control(session, cx)),
            )
    }

    fn render_session_account_control(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let accounts = self.state.chat_profiles(cx);
        let is_away = self.state.is_away();
        let provider = session.state.provider;
        let chat_key = session.state.chat_key;
        // Prefer the user-assigned profile name over the signed-in email in chat chrome.
        let mut account_text = chat_profile_chip_label(
            &session.state.profile_label,
            session.state.account_label.as_deref(),
        );
        // Whether the chat runs on the stored key, when its account can.
        let api_key_mode =
            creso_chats_client::account_menu::chat_api_key_mode(session.state, accounts);
        if let Some(uses_api_key) = api_key_mode {
            account_text.push_str(super::api_key_choice::chip_mode_suffix(uses_api_key));
        }

        if accounts.has_profile_choice(provider) {
            let key_stored = self.state.place(cx).key_stored();
            let profiles: Vec<(String, String)> = accounts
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
            Button::new(("session-account-menu", chat_key.number()))
                .xsmall()
                .ghost()
                .label(format!("{account_text} ▾"))
                .dropdown_menu(move |mut menu, _, _| {
                    for (prof_id, prof_label) in &profiles {
                        let pid = prof_id.clone();
                        let ws = workspace.clone();
                        menu = menu.item(
                            PopupMenuItem::new(prof_label.clone())
                                .checked(*prof_id == active_id)
                                .on_click(move |_, _window, cx| {
                                    let _ = ws.update(cx, |_, cx| {
                                        Chat::switch_session_account(chat_key, &pid, cx);
                                    });
                                }),
                        );
                    }
                    if let Some(uses_api_key) = api_key_mode {
                        menu = super::api_key_choice::add_menu_items(
                            menu.separator(),
                            uses_api_key,
                            chat_key,
                            &workspace,
                            key_stored,
                        );
                    }
                    if is_away {
                        return menu;
                    }
                    let ws = workspace.clone();
                    menu.separator().item(
                        PopupMenuItem::new(tr!("agents.conversation.manage_accounts")).on_click(
                            move |_, window, cx| {
                                let _ = ws.update(cx, |this, cx| {
                                    this.open_provider_settings(window, cx);
                                    this.expand_provider(provider, window, cx);
                                });
                            },
                        ),
                    )
                })
                .into_any_element()
        } else if is_away {
            // The other computer signs in; here only the account is named.
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(account_text)
                .into_any_element()
        } else if provider.terminal_login_hint().is_some() {
            Button::new(("session-provider-settings", chat_key.number()))
                .xsmall()
                .ghost()
                .label(tr!("agents.conversation.provider_setup"))
                .on_click(self.workspace_listener(move |this, _, window, cx| {
                    this.open_provider_settings(window, cx);
                    this.expand_provider(provider, window, cx);
                }))
                .into_any_element()
        } else {
            Button::new(("session-agy-switch-account", chat_key.number()))
                .xsmall()
                .ghost()
                .label(tr!("agents.conversation.switch_account"))
                .on_click(self.workspace_listener(move |this, _, window, cx| {
                    this.trigger_agent_account_login(provider, None, window, cx);
                }))
                .into_any_element()
        }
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
        let chat_key = session.state.chat_key;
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
                        ("session-err-md", session.state.chat_key.number()),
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
                        Button::new(("session-err-trust-btn", session.state.chat_key.number()))
                            .xsmall()
                            .label(tr!("agents.conversation.trust_workspace"))
                            .on_click(self.workspace_listener(move |this, _, _window, cx| {
                                if !this.says_set_up_there(cx) {
                                    this.trust_agent_workspace(chat_key, session_cwd.clone(), cx);
                                }
                            }))
                    } else {
                        Button::new(("session-err-login-btn", session.state.chat_key.number()))
                            .xsmall()
                            .label(if terminal_login {
                                tr!("agents.conversation.provider_setup")
                            } else if provider.supports_isolated_profiles() {
                                tr!("agents.conversation.manage_accounts")
                            } else {
                                tr!("agents.shared.sign_in")
                            })
                            .on_click(self.workspace_listener(move |this, _, window, cx| {
                                if this.says_set_up_there(cx) {
                                    return;
                                }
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
