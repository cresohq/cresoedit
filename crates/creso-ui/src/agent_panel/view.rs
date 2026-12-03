//! Fullscreen AI Workspace rendering, window-local session UI state, and plan preview chrome.

use crate::agent_panel::{AgentPanelView, surface::AgentPanelEvent};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use creso_agents::{AgentPlan, LocalSessionId, PlanTodo};
use creso_core::DocumentId;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    ClipboardItem, Context, Div, Focusable as _, InteractiveElement, IntoElement, ParentElement,
    Styled, Window, div, px, rems,
};

use super::{
    conversation::{ChatFileStatsCache, Timeline},
    dock::provider_icon,
    input::QueuedPromptEdit,
    rewind::RewindEdit,
    state::AgentSessionState,
};
use crate::agent_registry::{AgentRegistry, SharedCliState};
use crate::window_chrome::{traffic_light_drag_spacer, window_drag_flex_fill};
use crate::workspace::CresoWorkspace;

/// Window-local GPUI state for one chat tab (scroll timeline, expanded cards, inline edits).
pub(crate) struct SessionViewUi {
    /// Scratch editor tabs opened for plan review (`request_id` → doc).
    pub(crate) opened_plan_docs: HashMap<String, DocumentId>,
    pub(crate) queue_edit: Option<QueuedPromptEdit>,
    pub(super) rewind_edit: Option<RewindEdit>,
    pub(crate) expanded_thoughts: HashSet<u64>,
    pub(crate) expanded_tools: HashSet<u64>,
    pub(crate) expanded_tool_calls: HashSet<(u64, usize)>,
    /// Own prompts start collapsed; message ids here are fully expanded.
    pub(crate) expanded_user_messages: HashSet<u64>,
    pub(crate) copied_message_id: Option<u64>,
    pub(crate) changed_files_expanded: bool,
    pub(crate) changed_files_stats: ChatFileStatsCache,
    pub(super) timeline: Timeline,
}

impl Default for SessionViewUi {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionViewUi {
    pub(crate) fn new() -> Self {
        Self {
            opened_plan_docs: HashMap::new(),
            queue_edit: None,
            rewind_edit: None,
            expanded_thoughts: HashSet::new(),
            expanded_tools: HashSet::new(),
            expanded_tool_calls: HashSet::new(),
            expanded_user_messages: HashSet::new(),
            copied_message_id: None,
            changed_files_expanded: false,
            changed_files_stats: ChatFileStatsCache::default(),
            timeline: Timeline::new(),
        }
    }

    /// Returns to the latest message and resumes following new content.
    pub(crate) fn pin_timeline_to_bottom(&self) {
        self.timeline.pin_to_bottom();
    }
}

/// Borrowed view combining a global [`AgentSessionState`] with this window's [`SessionViewUi`].
#[derive(Clone, Copy)]
pub(crate) struct AgentSessionRef<'a> {
    pub(crate) state: &'a AgentSessionState,
    pub(crate) ui: &'a SessionViewUi,
}

impl AgentPanelView {
    /// Renders the Fullscreen AI Workspace inside the center area when toggled from the tab bar.
    pub(crate) fn render_agent_fullscreen_view(
        &self,
        reserve_traffic_lights: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .id("agent-fullscreen-root")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .size_full()
            .bg(theme.background)
            .child(self.render_fullscreen_topbar(reserve_traffic_lights, cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .child(self.render_fullscreen_rail(cx))
                    .child(self.render_fullscreen_stage(cx)),
            )
    }

    fn render_fullscreen_topbar(
        &self,
        reserve_traffic_lights: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let fg = theme.foreground;

        let mut left = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .child(
                Button::new("ai-full-back-files-btn")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::ChevronLeft).xsmall())
                    .label("Files")
                    .tooltip("Back to code editor (⌘I)")
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(AgentPanelEvent::ToggleFullscreen);
                    })),
            )
            .child(
                div()
                    .text_xs()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child("AI Workspace"),
            );

        for provider in self.state.profiles.enabled_providers() {
            let installed = cx
                .try_global::<SharedCliState>()
                .is_some_and(|cli| cli.is_installed(provider));
            left = left.child(
                Button::new(("ai-full-spawn", provider as usize))
                    .small()
                    .ghost()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(provider_icon(provider))
                            .child(provider.display_name()),
                    )
                    .tooltip(if installed {
                        format!("Start new {} agent", provider.display_name())
                    } else {
                        format!("Install {} CLI", provider.display_name())
                    })
                    .on_click(self.workspace_listener(move |this, _, window, cx| {
                        this.spawn_agent_session(provider, window, cx);
                    })),
            );
        }

        let right = Button::new("ai-full-settings-btn")
            .xsmall()
            .ghost()
            .icon(Icon::new(LucideIcon::Settings2).xsmall())
            .label("CLIs & Accounts")
            .on_click(self.workspace_listener(|this, _, window, cx| {
                this.open_agent_settings(window, cx);
            }));

        let mut bar = div()
            .id("ai-fullscreen-topbar")
            .flex()
            .flex_row()
            .items_center()
            .h(rems(2.1))
            .w_full()
            .px_2p5()
            .bg(theme.tab_bar)
            .border_b_1()
            .border_color(theme.border);

        if reserve_traffic_lights {
            bar = bar.child(traffic_light_drag_spacer());
        }

        bar.child(left)
            .child(window_drag_flex_fill("ai-fullscreen-topbar-drag"))
            .child(right)
    }

    fn render_fullscreen_rail(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let visible = self.visible_agent_sessions(cx);
        let archived_count = self.visible_archived_chats(cx).len();

        let mut active_list = div().flex().flex_col().gap_1().child(
            div()
                .text_xs()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(muted)
                .child(format!("ACTIVE ({})", visible.len())),
        );

        if visible.is_empty() {
            active_list = active_list.child(
                div()
                    .py_1()
                    .text_xs()
                    .text_color(muted)
                    .child("Start an agent above to begin."),
            );
        } else {
            for state in visible {
                active_list = active_list.child(self.render_agent_session_tab(state, true, cx));
            }
        }

        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(rems(16.0))
            .h_full()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.border)
            .p_2p5()
            .gap_3()
            .child(active_list)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .gap_1p5()
                    .pt_2()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(muted)
                            .child(Icon::new(LucideIcon::Inbox).xsmall())
                            .child(format!("ARCHIVE ({archived_count})")),
                    )
                    .child(self.render_workspace_archive_list("full", cx)),
            )
    }

    fn render_fullscreen_stage(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;

        if !self.any_enabled_cli_installed(cx) && self.visible_agent_sessions(cx).is_empty() {
            return div()
                .flex()
                .flex_1()
                .min_w(px(0.0))
                .p_6()
                .child(self.render_agent_onboarding_card(cx));
        }

        let Some(active_session) = self
            .active_agent_session_id(cx)
            .and_then(|id| self.agent_session_ref(id, cx))
        else {
            return div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(muted)
                .child("Start a new agent from the bar above.");
        };

        div()
            .flex()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .px_6()
            .py_3()
            .child(self.render_agent_conversation(active_session, false, cx))
    }
}

impl CresoWorkspace {
    /// Focuses the agent prompt composer when a chat is visible and no modal/overlay is open.
    pub(crate) fn focus_agent_prompt_if_visible(
        &self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let chat_visible = (self.config.agent_dock_visible
            && !self.agent_state(cx).show_archive_drawer)
            || self.agent_fullscreen_open;
        if chat_visible
            && self.active_agent_session_id(cx).is_some()
            && self.modal.active.is_none()
            && self.modal.agent_option_picker.is_none()
        {
            self.focus_agent_prompt_input(window, cx);
        }
    }

    /// Copies a chat message's full text to the system clipboard and flashes a checkmark.
    pub(crate) fn copy_agent_message(
        &mut self,
        local_id: LocalSessionId,
        msg_id: u64,
        cx: &mut Context<'_, Self>,
    ) {
        let Some((chat_id, text)) = self.agent_session(local_id, cx).and_then(|s| {
            s.message_text(msg_id)
                .map(|t| (s.chat_id.clone(), t.to_owned()))
        }) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.update_agent_state(cx, |agents| {
            agents.ui_for_chat_mut(&chat_id).copied_message_id = Some(msg_id);
        });
        self.set_info("Copied message to clipboard.");
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1400))
                .await;
            let _ = weak.update(cx, |this, cx| {
                let changed = this.update_agent_state(cx, |agents| {
                    let Some(ui) = agents
                        .ui_by_chat
                        .get_mut(&chat_id)
                        .filter(|ui| ui.copied_message_id == Some(msg_id))
                    else {
                        return false;
                    };
                    ui.copied_message_id = None;
                    true
                });
                if changed {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Toggles the Agent Dock or returns from fullscreen to the dock (`⌘L`).
    pub(crate) fn toggle_agent_dock(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.config.agent_dock_visible = dock_visibility_after_toggle(
            self.config.agent_dock_visible,
            self.agent_fullscreen_open,
        );
        self.agent_fullscreen_open = false;
        self.sync_workspace_chat_store(window, cx);
        if self.config.agent_dock_visible {
            self.update_agent_state(cx, |agents| agents.show_archive_drawer = false);
            AgentRegistry::park_idle_subprocesses(None, cx);
            if self.active_agent_session_id(cx).is_some() {
                self.focus_agent_prompt_input(window, cx);
            }
        } else {
            AgentRegistry::park_idle_subprocesses(None, cx);
            self.focus_active_editor(window, cx);
        }
        self.persist_config_async(cx);
        cx.notify();
    }

    /// Toggles the Fullscreen AI Workspace view (`⌘I` or Tab-Bar AI button).
    pub(crate) fn toggle_agent_fullscreen(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.agent_fullscreen_open = !self.agent_fullscreen_open;
        if self.agent_fullscreen_open {
            self.sync_workspace_chat_store(window, cx);
        }
        AgentRegistry::park_idle_subprocesses(None, cx);

        if self.agent_fullscreen_open {
            if self.active_agent_session_id(cx).is_some() {
                self.focus_agent_prompt_input(window, cx);
            } else {
                self.focus_handle(cx).focus(window, cx);
            }
        } else if self.config.agent_dock_visible
            && !self.agent_state(cx).show_archive_drawer
            && self.active_agent_session_id(cx).is_some()
        {
            self.focus_agent_prompt_input(window, cx);
        } else if let Some(diff) = &self.git.active_diff
            && let Some(state) = &diff.state
        {
            state.read(cx).focus_handle(cx).focus(window, cx);
        } else {
            self.focus_active_editor(window, cx);
        }
        cx.notify();
    }

    /// Opens `Settings → Agents` directly so users can install/update CLIs or manage accounts.
    pub(crate) fn open_agent_settings(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.open_settings_modal(window, cx);
        self.set_settings_category(crate::settings_modal::SettingsCategory::Agents, window, cx);
    }

    /// Opens or focuses the rendered Markdown preview for an agent plan.
    pub(crate) fn open_agent_plan_preview(
        &mut self,
        local_id: LocalSessionId,
        request_id: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some((chat_id, plan)) = self.agent_session(local_id, cx).and_then(|s| {
            s.find_plan(request_id)
                .cloned()
                .map(|p| (s.chat_id.clone(), p))
        }) else {
            return;
        };

        if let Some(doc_id) = self
            .agent_state(cx)
            .ui_by_chat
            .get(&chat_id)
            .and_then(|ui| ui.opened_plan_docs.get(request_id).copied())
            .filter(|id| self.tabs.document(*id).is_some())
        {
            self.agent_fullscreen_open = false;
            self.activate_open_tab(doc_id, window, cx);
            return;
        }

        let tab_name = agent_plan_tab_name(&plan);
        let content = format_agent_plan_markdown(&plan);
        self.agent_fullscreen_open = false;
        let doc_id = self.open_markdown_preview(tab_name, &content, window, cx);
        self.update_agent_state(cx, |agents| {
            agents
                .ui_for_chat_mut(&chat_id)
                .opened_plan_docs
                .insert(plan.request_id.clone(), doc_id)
        });
        self.set_info(format!(
            "Opened plan preview “{}”",
            plan_display_title(&plan)
        ));
        cx.notify();
    }
}

const fn dock_visibility_after_toggle(dock_visible: bool, fullscreen_open: bool) -> bool {
    fullscreen_open || !dock_visible
}

fn plan_display_title(plan: &AgentPlan) -> String {
    plan.name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map_or_else(|| String::from("Plan"), ToOwned::to_owned)
}

fn agent_plan_tab_name(plan: &AgentPlan) -> String {
    let title = plan_display_title(plan);
    let safe: String = title
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | ':' => '-',
            other => other,
        })
        .collect();
    format!("{safe}.md")
}

fn format_agent_plan_markdown(plan: &AgentPlan) -> String {
    let mut out = String::new();
    out.push_str("# ");
    out.push_str(&plan_display_title(plan));
    out.push_str("\n\n");
    if let Some(overview) = plan
        .overview
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        out.push_str(overview);
        out.push_str("\n\n");
    }
    let body = plan.plan_markdown.trim();
    if !body.is_empty() {
        out.push_str(body);
        out.push('\n');
    }
    let has_todos =
        !plan.todos.is_empty() || plan.phases.iter().any(|phase| !phase.todos.is_empty());
    if has_todos {
        out.push_str("\n## Todos\n\n");
        if plan.phases.is_empty() {
            for todo in &plan.todos {
                out.push_str(&format_plan_todo_markdown(todo));
            }
        } else {
            for phase in &plan.phases {
                out.push_str("### ");
                out.push_str(&phase.name);
                out.push_str("\n\n");
                for todo in &phase.todos {
                    out.push_str(&format_plan_todo_markdown(todo));
                }
            }
        }
    }
    out
}

fn format_plan_todo_markdown(todo: &PlanTodo) -> String {
    let mark = match todo.status {
        creso_agents::PlanTodoStatus::Completed => "x",
        _ => " ",
    };
    format!("- [{mark}] {}\n", todo.content)
}

#[cfg(test)]
mod tests {
    use creso_agents::{PlanDecision, PlanPhase, PlanTodoStatus};

    use super::*;

    #[test]
    fn dock_toggle_returns_from_fullscreen_regardless_of_saved_visibility() {
        assert!(dock_visibility_after_toggle(false, true));
        assert!(dock_visibility_after_toggle(true, true));
        assert!(dock_visibility_after_toggle(false, false));
        assert!(!dock_visibility_after_toggle(true, false));
    }

    #[test]
    fn formats_plan_preview_title_sections_and_checkboxes() {
        let plan = AgentPlan {
            name: Some(" Fix: agent/chat ".into()),
            overview: Some("  Review the handoff  ".into()),
            plan_markdown: "  Keep the queue intact.  ".into(),
            todos: Vec::new(),
            phases: vec![PlanPhase {
                name: "Verification".into(),
                todos: vec![
                    PlanTodo {
                        id: "1".into(),
                        content: "Run checks".into(),
                        status: PlanTodoStatus::Completed,
                    },
                    PlanTodo {
                        id: "2".into(),
                        content: "Review transcript".into(),
                        status: PlanTodoStatus::Pending,
                    },
                ],
            }],
            request_id: "plan".into(),
            tool_call_id: "call".into(),
            is_project: false,
            decision: PlanDecision::Pending,
        };
        assert_eq!(agent_plan_tab_name(&plan), "Fix- agent-chat.md");
        assert_eq!(
            format_agent_plan_markdown(&plan),
            "# Fix: agent/chat\n\nReview the handoff\n\nKeep the queue intact.\n\n## Todos\n\n### Verification\n\n- [x] Run checks\n- [ ] Review transcript\n"
        );
    }
}
