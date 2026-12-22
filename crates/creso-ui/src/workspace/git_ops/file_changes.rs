//! Git refreshes after files were written. Autosave writes after every edit, and every refresh
//! runs `git status` over the whole project, so refreshes during steady typing are spaced out.

use std::time::{Duration, Instant};

use gpui_kit::{Context, Task, Window};

use crate::workspace::CresoWorkspace;

/// Shortest time between two refreshes for written files.
const MIN_INTERVAL: Duration = Duration::from_millis(500);

/// When the last refresh for written files started, and the one that waits for its turn.
#[derive(Debug, Default)]
pub(crate) struct FileChangeRefresh {
    started: Option<Instant>,
    waiting: Option<Task<()>>,
}

/// How long a refresh requested at `now` has to wait after the last one.
fn wait(started: Option<Instant>, now: Instant) -> Option<Duration> {
    let elapsed = now.saturating_duration_since(started?);
    MIN_INTERVAL
        .checked_sub(elapsed)
        .filter(|wait| !wait.is_zero())
}

/// Refreshes Git after a file was written: at once after a pause, otherwise together with later
/// writes when [`MIN_INTERVAL`] is over.
pub(crate) fn refresh_after_file_change(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let state = &mut ws.git.file_changes;
    if state.waiting.is_some() {
        return;
    }
    let now = Instant::now();
    let Some(wait) = wait(state.started, now) else {
        state.started = Some(now);
        ws.refresh_git_async(window, cx);
        return;
    };
    state.waiting = Some(cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(wait).await;
        let _ = this.update_in(cx, |ws, window, cx| {
            ws.git.file_changes = FileChangeRefresh {
                started: Some(Instant::now()),
                waiting: None,
            };
            ws.refresh_git_async(window, cx);
        });
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_refreshes_in_quick_succession_wait() {
        let start = Instant::now();
        assert_eq!(wait(None, start), None);
        let soon = start + Duration::from_millis(120);
        assert_eq!(wait(Some(start), soon), Some(Duration::from_millis(380)));
        assert_eq!(wait(Some(start), start + MIN_INTERVAL), None);
        assert_eq!(wait(Some(soon), start), Some(MIN_INTERVAL));
    }
}
