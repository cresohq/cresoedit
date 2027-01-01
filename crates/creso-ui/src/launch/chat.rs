//! Shows the chat a launch names, once its project is open.

use std::time::Duration;

use creso_core::launch::ChatLink;
use creso_kit::{AnyWindowHandle, App, AsyncApp, Entity};
use creso_ui_agents::chats;
use tracing::warn;

use super::{tracked_windows, update_workspace};
use crate::workspace::CresoWorkspace;

/// Pause between two looks whether the chat arrived.
const PAUSE: Duration = Duration::from_millis(100);
/// How often to look (20 seconds): the chats of a project load after its window is open.
const MAX_LOOKS: u32 = 200;

pub(super) fn show_soon(link: ChatLink, cx: &App) {
    cx.spawn(async move |cx| show(&link, cx).await).detach();
}

#[expect(
    clippy::future_not_send,
    reason = "runs on GPUI's single-threaded foreground executor via cx.spawn"
)]
async fn show(link: &ChatLink, cx: &AsyncApp) {
    for _ in 0..MAX_LOOKS {
        if cx.update(|cx| try_show(link, cx)) {
            return;
        }
        cx.background_executor().timer(PAUSE).await;
    }
    warn!("The chat of a notification did not open");
    cx.update(|cx| {
        let window = window_of(link, cx).or_else(|| tracked_windows(cx).into_iter().next());
        update_workspace(window.as_ref(), cx, |workspace, _, cx| {
            workspace.set_error(tr!("app.agent_asks.not_opened"));
            cx.notify();
        });
    });
}

/// Whether the chat is shown now.
pub(crate) fn try_show(link: &ChatLink, cx: &mut App) -> bool {
    if chats::chat_by_id(&link.project, &link.chat_id, cx).is_none() {
        return false;
    }
    let Some(window) = window_of(link, cx) else {
        return false;
    };
    // The overview of another window knows the chats before this one shows their project.
    if window.1.read(cx).shown_project() != Some(&*link.project) {
        return false;
    }
    update_workspace(Some(&window), cx, |workspace, window, cx| {
        workspace.with_chat(cx, |chat, cx| {
            chat.reveal_agent_chat(&link.chat_id, window, cx);
        });
    });
    true
}

fn window_of(link: &ChatLink, cx: &App) -> Option<(AnyWindowHandle, Entity<CresoWorkspace>)> {
    let mut windows = tracked_windows(cx).into_iter();
    windows.find(|(_, workspace)| {
        let root = workspace.read(cx).launch_project_root();
        root.as_deref() == Some(link.project.as_path())
    })
}
