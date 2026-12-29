//! The question before the editor ends while agents work: they go on without it, unless the user
//! stops them here. One dialog per quit, and none when nothing works.

use std::time::SystemTime;

use creso_chats_client::protocol::Command;
use creso_kit::{App, Context, Task, Window};
use creso_ui_agents::chats;

use super::CresoWorkspace;
use crate::app_state;
use crate::modals::ConfirmDialog;

/// Most titles the dialog names.
const MOST_TITLES: usize = 5;

/// The buttons in the order they are added.
const STOP: usize = 1;
const GO_ON: usize = 2;

/// The agents that would go on.
#[derive(Debug, Default, PartialEq, Eq)]
struct Working {
    count: usize,
    /// Of the chats the user can see.
    titles: Vec<String>,
}

impl Working {
    fn now(cx: &App) -> Self {
        let now = SystemTime::now();
        let mut working = Self::default();
        let projects = chats::copy(cx)
            .into_iter()
            .flat_map(creso_chats_client::copy::ChatsCopy::projects);
        for (_, project) in projects {
            working.count += project.hidden_going_on(now);
            for chat in project.working_chats(now) {
                working.count += 1;
                working.titles.push(chat.title.trim().to_owned());
            }
        }
        working
    }

    fn detail(&self) -> String {
        let named = self.titles.iter().filter(|title| !title.is_empty());
        let mut lines: Vec<String> = named
            .take(MOST_TITLES)
            .map(|title| format!("• {title}"))
            .collect();
        if self.count > lines.len() && !lines.is_empty() {
            let more = self.count - lines.len();
            lines.push(tr_n!("workspace.leaving_agents.more", more));
        }
        let explained = tr!("workspace.leaving_agents.explained");
        let setting = tr!("workspace.leaving_agents.setting");
        let parts = [explained, &lines.join("\n"), setting];
        let parts: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
        parts.join("\n\n")
    }
}

/// Whether closing the editor now needs the question.
pub(crate) fn agents_need_question(cx: &App) -> bool {
    let asks = cx
        .try_global::<app_state::AppState>()
        .is_some_and(|app| app.config.confirm_quit_with_agents);
    // On Windows the agents end with the editor.
    cfg!(unix) && asks && Working::now(cx).count > 0
}

/// Asks what happens to the agents that work. `false`: the editor stays open.
pub(crate) fn confirm(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> Task<bool> {
    if ws.unsaved.asking {
        window.activate_window();
        return Task::ready(false);
    }
    ws.unsaved.asking = true;
    window.activate_window();
    let working = Working::now(cx);
    let title = tr_n!("workspace.leaving_agents.title", working.count);
    let answer = ConfirmDialog::new("leave-agents", title)
        .detail(working.detail())
        .secondary(tr!("common.cancel"))
        .danger(tr!("workspace.leaving_agents.stop"))
        .primary(tr!("workspace.leaving_agents.go_on"))
        .open(window, cx);
    cx.spawn(async move |this, cx| {
        let answer = answer.await;
        let _ = this.update(cx, |ws, _| ws.unsaved.asking = false);
        if answer == Some(STOP) {
            // The chat manager sees to it, also once the editor is gone.
            cx.update(|cx| chats::tell(Command::StopWork, cx));
        }
        matches!(answer, Some(STOP | GO_ON))
    })
}

#[cfg(test)]
mod tests {
    use super::Working;

    #[test]
    fn names_only_what_the_user_can_see() {
        let working = |count, titles: &[&str]| Working {
            count,
            titles: titles.iter().map(|title| (*title).to_owned()).collect(),
        };
        assert!(!working(1, &[]).detail().contains('•'), "a hidden one");
        assert!(!working(1, &[""]).detail().contains('•'), "without a title");
        let one = working(1, &["Fix the login"]).detail();
        assert!(one.contains("• Fix the login") && !one.contains("more"));
        let many = working(8, &["a", "b", "c", "d", "e", "f"]).detail();
        assert!(many.contains("• e") && !many.contains("• f"));
        assert!(many.contains("3 more"), "{many}");
    }
}
