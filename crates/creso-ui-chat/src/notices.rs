//! What the user has to hear about the chat manager and the saved chats, and what to do about it.

use std::path::PathBuf;

use creso_chats_client::connection::LineEnd;
use creso_chats_client::copy::{ChatCopy, ProjectCopy};
use creso_chats_client::protocol::{ChatAction, Command};
use creso_chats_client::store::{StoreError, StoreProblem};
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
};
use creso_kit::{
    App, Context, Div, InteractiveElement, ParentElement, Pixels, SharedString, Stateful,
    StatefulInteractiveElement, Styled, div, px,
};
use creso_ui_agents::away;
use creso_ui_agents::chats::{self, ManagerState};
use creso_ui_agents::wording::store_error;

use crate::away::connection_text;
use crate::conversation::format_queue_preview;
use crate::{AgentPanelView, AgentSessionRef};

/// Room for about three notices.
const STACK_HEIGHT: Pixels = px(220.0);

/// A notice the user can hide.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Notice {
    Saved(StoreProblem),
    /// The chat with this id exists twice.
    Copy(String),
}

/// What helps when there is something with the chat manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Remedy {
    TryAgain,
    /// Do not wait for the agents that work.
    ChangeNow,
}

/// What there is to know about the chat manager, and what helps. `None` while it runs or starts,
/// which only takes a moment.
fn manager_text(state: &ManagerState) -> Option<(String, Remedy)> {
    Some(match state {
        ManagerState::Starting | ManagerState::Running => return None,
        ManagerState::Updating(chats) => {
            let titles: Vec<&str> = chats.iter().map(|chat| chat.title.as_str()).collect();
            let titles = titles.join(", ");
            let text = if chats.iter().all(|chat| chat.asks) {
                tr_n!("agents.manager.updating_asks", chats.len(), titles)
            } else {
                tr_n!("agents.manager.updating", chats.len(), titles)
            };
            (text, Remedy::ChangeNow)
        }
        ManagerState::Waiting(report) => {
            let titles: Vec<&str> = report.work.iter().map(|work| work.title.as_str()).collect();
            let titles = titles.join(", ");
            (
                tr_n!("agents.manager.waiting", report.total, titles),
                Remedy::ChangeNow,
            )
        }
        ManagerState::Crashes => (
            String::from(tr!("agents.manager.crashes")),
            Remedy::TryAgain,
        ),
        ManagerState::Failed(end) => (
            match end {
                LineEnd::Lost | LineEnd::HandedOver => {
                    String::from(tr!("agents.manager.not_running"))
                }
                LineEnd::UpdateThisProgram(version) => {
                    tr!("agents.manager.update_needed", version)
                }
                LineEnd::NotUnderstood => String::from(tr!("agents.manager.not_understood")),
                LineEnd::DidNotStart(status) => tr!("agents.manager.did_not_start", status),
                LineEnd::NotAnswering => String::from(tr!("agents.manager.not_answering")),
                LineEnd::Failed(reason) => tr!("agents.manager.failed", reason),
            },
            Remedy::TryAgain,
        ),
    })
}

/// What the user can do about a problem with the saved chats.
fn fix(error: &StoreError) -> &'static str {
    match error {
        StoreError::InUse => tr!("agents.notices.fix_in_use"),
        StoreError::NewerVersion => tr!("agents.notices.fix_newer_version"),
        StoreError::DiskFull => tr!("agents.notices.fix_disk_full"),
        StoreError::NoAccess(_) => tr!("agents.notices.fix_no_access"),
        StoreError::Damaged(_) | StoreError::Other(_) => "",
    }
}

fn not_loaded_text(error: &StoreError) -> String {
    let reason = store_error(error);
    let text = tr!("agents.notices.not_loaded", reason, fix = fix(error));
    text.trim_end().to_owned()
}

/// `title` finds the title of a chat by its id.
fn problem_text(problem: &StoreProblem, title: impl Fn(&str) -> String) -> String {
    let text = match problem {
        StoreProblem::SetAside { chat, .. } => chat.as_ref().map_or_else(
            || String::from(tr!("agents.notices.damaged_file")),
            |chat| tr!("agents.notices.damaged_chat", chat = title(chat)),
        ),
        StoreProblem::OldDamaged { .. } => String::from(tr!("agents.notices.old_damaged")),
        StoreProblem::Unreadable { reason, .. } => tr!("agents.notices.unreadable", reason),
        StoreProblem::Newer { chat, .. } => chat.as_ref().map_or_else(
            || String::from(tr!("agents.notices.newer_file")),
            |chat| tr!("agents.notices.newer_chat", chat = title(chat)),
        ),
        StoreProblem::NotSaved { chat, error } => tr!(
            "agents.notices.not_saved",
            chat = title(chat),
            reason = store_error(error),
            fix = fix(error)
        ),
        StoreProblem::NotTakenOver(error) => tr!(
            "agents.notices.not_taken_over",
            reason = store_error(error),
            fix = fix(error)
        ),
    };
    text.trim_end().to_owned()
}

/// The file a problem is about.
const fn file_of(problem: &StoreProblem) -> Option<&PathBuf> {
    match problem {
        StoreProblem::SetAside { kept, .. } => Some(kept),
        StoreProblem::OldDamaged { file }
        | StoreProblem::Unreadable { file, .. }
        | StoreProblem::Newer { file, .. } => Some(file),
        StoreProblem::NotSaved { .. } | StoreProblem::NotTakenOver(_) => None,
    }
}

fn title_in(project: &ProjectCopy, chat_id: &str) -> String {
    let open = project.chat_by_id(chat_id).map(|chat| chat.title.clone());
    let title = open.or_else(|| Some(project.archived_chat(chat_id)?.title.clone()));
    title.unwrap_or_else(|| chat_id.to_owned())
}

/// Whether messages of the chat wait until the user says so.
fn queue_waits_for_user(chat: &ChatCopy) -> bool {
    chat.queue_paused && !(chat.prompt_queue.is_empty() && chat.scheduled_prompts.is_empty())
}

impl AgentPanelView {
    /// What is wrong with the chats of the shown project, if anything is.
    pub(super) fn render_project_notices(&self, cx: &Context<'_, Self>) -> Option<Stateful<Div>> {
        let mut notices = Vec::new();
        if self.state.is_away() {
            notices.extend(self.connection_notice(cx));
        } else if let Some((text, remedy)) = chats::manager_state(cx).and_then(manager_text) {
            let remedy = match remedy {
                Remedy::TryAgain => button("chat-manager-retry", tr!("agents.manager.try_again"))
                    .on_click(|_, _, cx| chats::try_again(cx)),
                Remedy::ChangeNow => button("chat-manager-now", tr!("agents.manager.change_now"))
                    .tooltip(tr!("agents.manager.change_now_tooltip"))
                    .on_click(|_, _, cx| chats::change_now(cx)),
            };
            notices.push(notice(text, Some(remedy), None, cx));
        }
        if let Some(project) = self.runtime(cx) {
            self.add_store_notices(project, &mut notices, cx);
        }
        stack("chat-project-notices", notices)
    }

    /// What is with the computer the shown project is on, and what the user can do.
    fn connection_notice(&self, cx: &Context<'_, Self>) -> Option<Div> {
        let Some(computer) = self.state.computer(cx) else {
            return Some(notice(
                tr!("computers.window.removed").into(),
                None,
                None,
                cx,
            ));
        };
        if let Some((text, only_pairing_helps)) = connection_text(computer) {
            let id = computer.id.clone();
            let remedy = if only_pairing_helps {
                button("computer-pair-again", tr!("computers.window.pair_again")).on_click(
                    self.workspace_listener(move |this, _, window, cx| {
                        this.pair_computer_again(&id, window, cx);
                    }),
                )
            } else {
                button("computer-try-now", tr!("computers.window.try_now"))
                    .on_click(move |_, _, cx| away::try_now(&id, cx))
            };
            return Some(notice(text, Some(remedy), None, cx));
        }
        let project = self.state.attached_cwd.as_deref()?;
        let about = computer.about.as_ref()?;
        let is_there = about.projects.iter().any(|there| there.path == project);
        let text = || tr!("computers.window.unavailable", name = computer.name);
        (!is_there).then(|| notice(text(), None, None, cx))
    }

    fn add_store_notices(
        &self,
        project: &ProjectCopy,
        notices: &mut Vec<Div>,
        cx: &Context<'_, Self>,
    ) {
        if let Some(error) = &project.load_error {
            let again = retry("chats-load-retry", project.root_path.clone());
            notices.push(notice(not_loaded_text(error), Some(again), None, cx));
        }
        for (index, problem) in project.problems.iter().enumerate() {
            let hidden = Notice::Saved(problem.clone());
            if self.hidden_notices.contains(&hidden) {
                continue;
            }
            let text = problem_text(problem, |id| title_in(project, id));
            if matches!(problem, StoreProblem::NotSaved { .. }) {
                let again = retry(("chat-save-retry", index), project.root_path.clone());
                notices.push(notice(text, Some(again), None, cx));
                continue;
            }
            let file = file_of(problem).filter(|_| !self.state.is_away());
            let show = file.cloned().map(|file| {
                button(
                    ("chat-problem-file", index),
                    tr!("agents.notices.show_file"),
                )
                .on_click(move |_, _, cx| cx.reveal_path(&file))
            });
            let hide = Self::hide_button(("chat-problem-hide", index), hidden, cx);
            notices.push(notice(text, show, Some(hide), cx));
        }
    }

    fn hide_button(
        id: impl Into<creso_kit::ElementId>,
        hides: Notice,
        cx: &Context<'_, Self>,
    ) -> Button {
        Button::new(id)
            .xsmall()
            .ghost()
            .icon(Icon::new(LucideIcon::X).xsmall())
            .tooltip(tr!("agents.notices.dismiss"))
            .accessibility_label(tr!("agents.notices.dismiss"))
            .on_click(cx.listener(move |panel, _, _, cx| {
                panel.hidden_notices.insert(hides.clone());
                cx.notify();
            }))
    }

    /// What the user has to decide about one chat, if there is something.
    pub(super) fn render_chat_notices(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Option<Stateful<Div>> {
        let chat = session.state;
        let key = chat.chat_key;
        let mut notices = Vec::new();
        if let Some(unasked) = &chat.unasked {
            let mut text = String::from(tr!("agents.notices.unasked"));
            if let Some(last) = unasked.last.back() {
                text.push(' ');
                text.push_str(&tr_n!("agents.notices.allowed", unasked.count, last));
            }
            notices.push(notice(text, None, None, cx));
        }
        let hides = Notice::Copy(chat.chat_id.clone());
        if let Some(other) = &chat.copy_of
            && !self.hidden_notices.contains(&hides)
        {
            let other = self
                .runtime(cx)
                .and_then(|project| Some(project.chat_by_id(other)?.title.clone()));
            let text = other.map_or_else(
                || String::from(tr!("agents.notices.copy_of_unknown")),
                |title| tr!("agents.notices.copy_of", title),
            );
            let hide = Self::hide_button(("chat-copy-hide", key.number()), hides, cx);
            notices.push(notice(text, None, Some(hide), cx));
        }
        for message in &chat.being_sent {
            let text = chat.message_text(*message).unwrap_or_default();
            let text = tr!(
                "agents.notices.maybe_sent",
                text = format_queue_preview(text, 0)
            );
            let settle = |id: &'static str, label: &'static str, again: bool| {
                let message = *message;
                button((id, message), label).on_click(self.workspace_listener(
                    move |_, _, _, cx| {
                        cx.act_or_say(key, ChatAction::SettleSent { message, again });
                    },
                ))
            };
            let again = settle("chat-send-again", tr!("agents.notices.send_again"), true);
            let leave = settle(
                "chat-leave-sent",
                tr!("agents.notices.already_there"),
                false,
            )
            .tooltip(tr!("agents.notices.already_there_tooltip"));
            notices.push(notice(text, [again, leave], None, cx));
        }
        if queue_waits_for_user(chat) {
            let resume = button(
                ("chat-queue-resume", key.number()),
                tr!("agents.notices.resume"),
            )
            .on_click(self.workspace_listener(move |_, _, _, cx| {
                cx.act_or_say(key, ChatAction::ResumeQueue);
            }));
            let text = String::from(tr!("agents.notices.queue_paused"));
            notices.push(notice(text, Some(resume), None, cx));
        }
        stack("chat-notices", notices)
    }
}

fn button(id: impl Into<creso_kit::ElementId>, label: &'static str) -> Button {
    Button::new(id).xsmall().ghost().label(label)
}

fn retry(id: impl Into<creso_kit::ElementId>, project: PathBuf) -> Button {
    button(id, tr!("agents.manager.try_again")).on_click(move |_, _, cx| {
        let project = project.clone();
        chats::tell(Command::RetryStore { project }, cx);
    })
}

/// The notices below each other. Many of them scroll, so that the chat stays usable.
fn stack(id: &'static str, notices: Vec<Div>) -> Option<Stateful<Div>> {
    (!notices.is_empty()).then(|| {
        div()
            .id(id)
            .flex_shrink_0()
            .max_h(STACK_HEIGHT)
            .overflow_y_scroll()
            .child(div().flex().flex_col().gap_1p5().children(notices))
    })
}

fn notice(
    text: String,
    actions: impl IntoIterator<Item = Button>,
    hide: Option<Button>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let accent = theme.warning;
    let actions: Vec<Button> = actions.into_iter().collect();
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap_1p5()
        .min_w(px(0.0))
        .px_2p5()
        .py_1p5()
        .rounded_md()
        .bg(accent.opacity(0.12))
        .border_1()
        .border_color(accent.opacity(0.55))
        .child(
            Icon::new(LucideIcon::TriangleAlert)
                .xsmall()
                .text_color(accent),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .gap_1()
                .min_w(px(0.0))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.foreground)
                        .child(SharedString::from(text)),
                )
                .children((!actions.is_empty()).then(|| {
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap_1()
                        .children(actions)
                })),
        )
        .children(hide)
}

#[cfg(test)]
mod tests;
