//! Agent view rendering, window-local session UI state, and plan preview chrome.

use crate::AgentPanelView;
use creso_chats_client::copy::ChatKey;
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use creso_agents::{AgentPlan, PlanTodo};
use creso_core::DocumentId;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{ActiveTheme, Icon, Sizable, WindowExt as _};
use creso_kit::{
    ClipboardItem, Context, Div, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, Window, div, px, rems,
};

use super::{
    chat_column::in_column,
    conversation::{ChatFileStatsCache, Timeline},
    input::{Draft, QueuedPromptEdit},
    rewind::RewindEdit,
};
use crate::event_ui::Asking;
use crate::read_aloud::Reading;
use crate::selectable_markdown::selectable_markdown_view;
use crate::{Chat, ChatContext, ChatSettingsPage};
use creso_chats_client::copy::ChatCopy;
use creso_chats_client::protocol::Command;
use creso_ui_agents::chats;
use creso_ui_shared::window_chrome::{
    has_traffic_lights, left_corner, right_corner, window_drag_flex_fill,
};
use creso_ui_shared::window_frame::HeldCorners;

/// Window-local GPUI state for one chat tab (scroll timeline, expanded cards, inline edits).
pub struct SessionViewUi {
    /// Scratch editor tabs opened for plan review (`request_id` → doc).
    pub(crate) opened_plan_docs: HashMap<String, DocumentId>,
    pub(crate) queue_edit: Option<QueuedPromptEdit>,
    pub(super) rewind_edit: Option<RewindEdit>,
    /// Messages that could not be sent and wait for room in the composer.
    pub(crate) unsent: VecDeque<Draft>,
    pub(crate) expanded_thoughts: HashSet<u64>,
    pub(crate) expanded_tools: HashSet<u64>,
    pub(crate) expanded_tool_calls: HashSet<(u64, usize)>,
    /// Own prompts start collapsed; message ids here are fully expanded.
    pub(crate) expanded_user_messages: HashSet<u64>,
    pub(crate) copied_message_id: Option<u64>,
    /// The reply that is read aloud.
    pub(crate) reading: Option<Reading>,
    pub(crate) changed_files_expanded: bool,
    pub(crate) changed_files_stats: ChatFileStatsCache,
    pub(super) timeline: Timeline,
}

impl std::fmt::Debug for SessionViewUi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionViewUi").finish_non_exhaustive()
    }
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
            unsent: VecDeque::new(),
            expanded_thoughts: HashSet::new(),
            expanded_tools: HashSet::new(),
            expanded_tool_calls: HashSet::new(),
            expanded_user_messages: HashSet::new(),
            copied_message_id: None,
            reading: None,
            changed_files_expanded: false,
            changed_files_stats: ChatFileStatsCache::default(),
            timeline: Timeline::new(),
        }
    }

    /// Returns to the latest message and resumes following new content.
    pub fn pin_timeline_to_bottom(&self) {
        self.timeline.pin_to_bottom();
    }
}

/// Borrowed view combining a global [`ChatCopy`] with this window's [`SessionViewUi`].
#[derive(Clone, Copy)]
pub struct AgentSessionRef<'a> {
    pub(crate) state: &'a ChatCopy,
    pub(crate) ui: &'a SessionViewUi,
}

impl std::fmt::Debug for AgentSessionRef<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentSessionRef").finish_non_exhaustive()
    }
}

/// Height of the bar above the agent panel in the center area.
pub const AGENT_BAR_REMS: f32 = 2.1;

impl AgentPanelView {
    /// Renders the agent view inside the center area when toggled from the tab bar.
    pub(crate) fn render_agent_fullscreen_view(
        &self,
        corners: HeldCorners,
        rem: creso_kit::Pixels,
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
            .child(self.render_fullscreen_topbar(corners, cx))
            .child(self.render_fullscreen_body(self.render_noticed_stage(cx), rem, cx))
    }

    /// The stage below the project's notices, which are as wide as the chat and leave the chat
    /// list alone.
    fn render_noticed_stage(&self, cx: &Context<'_, Self>) -> Div {
        let stage = self.render_fullscreen_stage(cx);
        let Some(notices) = self.render_project_notices(cx) else {
            return stage;
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .child(
                div()
                    .flex_shrink_0()
                    .px_6()
                    .pt_3()
                    .child(in_column(self.chat_column(), notices)),
            )
            .child(div().flex().flex_1().min_h(px(0.0)).child(stage))
    }

    fn render_fullscreen_topbar(
        &self,
        corners: HeldCorners,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let is_away = self.state.is_away();

        let left = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .children(
                self.rail_on_left()
                    .then(|| self.render_rail_toggle_button()),
            )
            // Without the sidebar there is no other place for it.
            .children(
                self.rail_is_collapsed()
                    .then(|| self.render_navigation_header(cx)),
            )
            .child(self.render_new_agent_buttons(cx).flex_nowrap());

        // The other computer sets up its own agent CLIs and accounts.
        let right = (!is_away).then(|| {
            Button::new("ai-full-settings-btn")
                .xsmall()
                .ghost()
                .icon(Icon::new(LucideIcon::Settings2).xsmall())
                .label(tr!("agents.agent_panel.clis_accounts"))
                .on_click(self.workspace_listener(|this, _, window, cx| {
                    this.open_provider_settings(window, cx);
                }))
        });

        div()
            .id("ai-fullscreen-topbar")
            .flex()
            .flex_row()
            .items_center()
            .h(rems(AGENT_BAR_REMS))
            .w_full()
            .px_2p5()
            .bg(theme.tab_bar)
            .border_b_1()
            .border_color(theme.border)
            .children(
                // The corners reach the window edge, over the padding of the bar; the padding
                // before the traffic lights stays.
                left_corner(corners.left, &self.window_frame, cx).map(|corner| {
                    if has_traffic_lights() {
                        corner
                    } else {
                        corner.ml_neg_2p5()
                    }
                }),
            )
            .child(if has_traffic_lights() {
                left
            } else {
                // Many providers must not push the window buttons out of the window.
                left.min_w_0().overflow_hidden()
            })
            .child(window_drag_flex_fill("ai-fullscreen-topbar-drag"))
            .children(right)
            .children((!self.rail_on_left()).then(|| self.render_rail_toggle_button()))
            .children(right_corner(corners.right, &self.window_frame, cx).map(Styled::mr_neg_2p5))
    }

    fn render_fullscreen_stage(&self, cx: &Context<'_, Self>) -> Div {
        if let Some(feature) = self.render_feature_stage() {
            return div().flex().flex_1().min_w(px(0.0)).h_full().child(feature);
        }
        if let Some(preview) = &self.archive_preview {
            return div()
                .flex()
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .px_6()
                .py_3()
                .child(self.render_archive_preview(preview, cx));
        }
        let theme = cx.theme();
        let muted = theme.muted_foreground;

        if self.shows_cli_onboarding(cx) && self.visible_agent_sessions(cx).is_empty() {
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
                .child(tr!("agents.agent_panel.start_a_new_agent_from_the"));
        };

        div()
            .flex()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .px_6()
            .py_3()
            .child(self.render_agent_conversation(active_session, cx))
    }
}

impl Chat {
    /// Focuses the agent prompt composer when a chat is visible and no modal/overlay is open.
    pub fn focus_agent_prompt_if_visible(&self, window: &mut Window, cx: &mut ChatContext<'_>) {
        let chat_visible = self.places().has_chat()
            && (self.is_chat_fullscreen() || !self.agent_state(cx).show_archive_drawer);
        if chat_visible
            && self.active_agent_session_id(cx).is_some()
            && !self.has_dialog()
            && self.chat_window().option_picker.is_none()
        {
            self.focus_agent_prompt_input(window, cx);
        }
    }

    /// Copies a chat message's full text to the system clipboard and flashes a checkmark.
    pub(crate) fn copy_agent_message(
        &mut self,
        chat_key: ChatKey,
        msg_id: u64,
        cx: &mut ChatContext<'_>,
    ) {
        let Some((chat_id, text)) = self.agent_session_or_preview(chat_key, cx).and_then(|s| {
            s.message_text(msg_id)
                .map(|t| (s.chat_id.clone(), t.to_owned()))
        }) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.update_agent_state(cx, |agents| {
            agents.ui_for_chat_mut(&chat_id).copied_message_id = Some(msg_id);
        });
        self.set_info(tr!("agents.agent_panel.copied_message_to_clipboard"));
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

    /// Hides the sidebar with the chats, or brings it back as it was (`⌘L`): the chat list of the
    /// agent view, or the dock beside the code. The view itself stays.
    pub fn toggle_chat_sidebar(&mut self, window: &mut Window, cx: &mut ChatContext<'_>) {
        let places = self.toggle_sidebar_place(cx);
        self.panel().update(cx, |panel, _| panel.rail_peek = false);
        self.navigation_changed(window, cx);
        if places.agent {
            // The keys may have gone to a field of the list.
            if !places.rail {
                self.focus_handle().focus(window, cx);
                self.focus_agent_prompt_if_visible(window, cx);
            }
            return;
        }
        if !places.dock {
            chats::tell(Command::ParkIdle { except: None }, cx);
            self.focus_editor(window, cx);
        } else if places.has_chat() {
            self.show_dock_chat(window, cx);
        }
    }

    /// Shows the chat beside the code, unless the conversation is on the screen already.
    pub fn open_chat_panel(&mut self, window: &mut Window, cx: &mut ChatContext<'_>) {
        if !self.places().has_chat() {
            self.make_chat_visible(cx);
            self.show_dock_chat(window, cx);
        }
    }

    fn show_dock_chat(&mut self, window: &mut Window, cx: &mut ChatContext<'_>) {
        self.sync_workspace_chat_store(cx);
        self.update_agent_state(cx, |agents| agents.show_archive_drawer = false);
        chats::tell(Command::ParkIdle { except: None }, cx);
        if self.active_agent_session_id(cx).is_some() {
            self.focus_agent_prompt_input(window, cx);
        }
    }

    /// Only explicit view switches change the default. Tasks and tools can still
    /// temporarily reveal the other view.
    pub fn switch_workspace_view(&mut self, window: &mut Window, cx: &mut ChatContext<'_>) {
        let was_fullscreen = self.is_chat_fullscreen();
        self.toggle_agent_fullscreen(window, cx);
        let fullscreen = self.is_chat_fullscreen();
        if fullscreen == was_fullscreen {
            return;
        }
        self.view_chosen(window, cx);
        if self.config().agent_fullscreen_start != fullscreen {
            self.config_mut().agent_fullscreen_start = fullscreen;
            self.save_config(cx);
        }
    }

    /// Toggles fullscreen without changing the saved view.
    pub fn toggle_agent_fullscreen(&mut self, window: &mut Window, cx: &mut ChatContext<'_>) {
        self.set_chat_fullscreen(!self.is_chat_fullscreen());
        if self.is_chat_fullscreen() {
            self.sync_workspace_chat_store(cx);
            self.panel().update(cx, AgentPanelView::resume_github_stage);
        }
        chats::tell(Command::ParkIdle { except: None }, cx);

        if self.is_chat_fullscreen() {
            if self.active_agent_session_id(cx).is_some() {
                self.focus_agent_prompt_input(window, cx);
            } else {
                self.focus_handle().focus(window, cx);
            }
        } else if self.places().has_chat()
            && !self.agent_state(cx).show_archive_drawer
            && self.active_agent_session_id(cx).is_some()
        {
            self.focus_agent_prompt_input(window, cx);
        } else {
            self.focus_center(window, cx);
        }
        cx.notify();
    }

    /// Switches the dock's chat tabs between Compact and Expanded view and saves the choice.
    ///
    /// The panel is notified through the config sync; the workspace itself does not change.
    pub fn toggle_agent_chat_tabs_compact(&mut self, cx: &mut ChatContext<'_>) {
        self.config_mut().agent_chat_tabs_compact = !self.config().agent_chat_tabs_compact;
        self.save_config(cx);
    }

    /// Opens `Settings → AI → Delegation`, where the agents chats may delegate to are set up.
    pub(crate) fn open_delegation_settings(
        &mut self,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        self.open_settings_page(ChatSettingsPage::Delegation, window, cx);
    }

    /// Opens `Settings → Providers` directly so users can install/update CLIs or manage accounts.
    pub(crate) fn open_provider_settings(&mut self, window: &mut Window, cx: &mut ChatContext<'_>) {
        self.open_settings_page(ChatSettingsPage::Providers, window, cx);
    }

    /// Opens or focuses the rendered Markdown preview for an agent plan.
    pub(crate) fn open_agent_plan_preview(
        &mut self,
        chat: &Asking,
        request_id: &str,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        let shown = match chat {
            Asking::Open(key) => self.agent_session(*key, cx).and_then(|chat| {
                let plan = chat.find_plan(request_id)?.clone();
                Some((chat.chat_id.clone(), plan))
            }),
            // The archive shows the plan of a chat that is being restored.
            Asking::Restoring(chat_id) => {
                let project = self.agent_runtime(cx);
                let chat = project.and_then(|project| project.restoring_chat(chat_id));
                let plan = chat.and_then(|chat| chat.plan.clone());
                plan.filter(|plan| plan.request_id == request_id)
                    .map(|plan| (chat_id.clone(), plan))
            }
        };
        let Some((chat_id, plan)) = shown else {
            return;
        };

        if self.is_away(cx) {
            // This window has no tabs.
            show_plan(&plan, window, cx);
            return;
        }
        if let Some(doc_id) = self
            .agent_state(cx)
            .ui_by_chat
            .get(&chat_id)
            .and_then(|ui| ui.opened_plan_docs.get(request_id).copied())
            .filter(|id| self.document(*id).is_some())
        {
            self.set_chat_fullscreen(false);
            self.show_document(doc_id, window, cx);
            return;
        }

        let tab_name = agent_plan_tab_name(&plan);
        let content = format_agent_plan_markdown(&plan);
        self.set_chat_fullscreen(false);
        let doc_id = self.open_markdown(tab_name, &content, window, cx);
        self.update_agent_state(cx, |agents| {
            agents
                .ui_for_chat_mut(&chat_id)
                .opened_plan_docs
                .insert(plan.request_id.clone(), doc_id)
        });
        self.set_info(tr!(
            "agents.agent_panel.opened_plan_preview",
            plan = plan_display_title(&plan)
        ));
        cx.notify();
    }
}

/// Shows a plan in a dialog.
fn show_plan(plan: &AgentPlan, window: &mut Window, cx: &mut ChatContext<'_>) {
    let title: SharedString = plan_display_title(plan).into();
    let content: SharedString = format_agent_plan_markdown(plan).into();
    let chat = cx.handle();
    window.open_dialog(cx, move |dialog, window, _| {
        let room = window.viewport_size();
        dialog
            .centered()
            .w((window.rem_size() * 44.0).min(room.width * 0.94))
            .title(title.clone())
            .child(
                div()
                    .id("agent-plan-dialog")
                    .max_h(room.height * 0.7)
                    .overflow_y_scroll()
                    .child(selectable_markdown_view(
                        "agent-plan-dialog-text",
                        content.clone(),
                        &chat,
                    )),
            )
    });
}

fn plan_display_title(plan: &AgentPlan) -> String {
    plan.name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map_or_else(
            || String::from(tr!("agents.shared.plan")),
            ToOwned::to_owned,
        )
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
            decision: PlanDecision::Pending,
        };
        assert_eq!(agent_plan_tab_name(&plan), "Fix- agent-chat.md");
        assert_eq!(
            format_agent_plan_markdown(&plan),
            "# Fix: agent/chat\n\nReview the handoff\n\nKeep the queue intact.\n\n## Todos\n\n### Verification\n\n- [x] Run checks\n- [ ] Review transcript\n"
        );
    }
}
