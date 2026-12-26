//! Read-only terminal tabs that follow an agent's background command while it runs.
//!
//! The tab runs `tail -F` on the file the agent CLI writes the command's output to. When the
//! agent reports the task ended, the tab reads what is left, stops following, and keeps the
//! output with a closing line. Closing the tab only stops the `tail`, never the task.

use std::sync::Arc;
use std::time::Duration;

use async_channel::Receiver;
use creso_agents::BackgroundTaskState;
use creso_terminal::{TerminalError, TerminalSession};
use creso_ui_shared::background_task::FollowKey;
use gpui_kit::{Context, Task, Window};

use super::background_follow::{
    FOLLOW_PROGRAM, FollowEnding, FollowedTask, ended_notice, follow_args, follow_tab_label,
    no_output_hint,
};
use super::{TerminalLayoutProps, TerminalTab, TerminalView};

/// Time `tail` gets to print the last output after the task ended (it may poll once a second).
const FINAL_OUTPUT_GRACE: Duration = Duration::from_millis(1_100);
/// How long the tab waits for `tail` to exit after the hang-up before it adds the closing line.
const EXIT_WAIT_STEP: Duration = Duration::from_millis(25);
const EXIT_WAIT_STEPS: u32 = 40;

/// What a follow tab knows about its task.
pub(super) struct FollowState {
    key: FollowKey,
    name: String,
    /// How the task ended, once the tab finished (after the last output).
    ended: Option<FollowEnding>,
    /// Set as soon as the task is known to have ended, before the tab finishes.
    task_over: bool,
    /// Whether the tab showed output once, so clearing it does not bring the hint back.
    saw_output: bool,
    /// Waits for the task's end; dropped with the tab.
    _watch: Task<()>,
}

impl TerminalTab {
    /// Whether keyboard input must not reach the tab's program (follow tabs only read along).
    pub(super) const fn is_read_only(&self) -> bool {
        self.follow.is_some()
    }

    /// Strip label of a follow tab (`None` for other tabs).
    pub(super) fn follow_label(&self) -> Option<String> {
        let follow = self.follow.as_ref()?;
        Some(follow_tab_label(&follow.name, follow.ended))
    }

    /// Panel hint of a follow tab: it only reads along, then says how the task ended.
    pub(super) fn follow_hint(&self) -> Option<String> {
        let follow = self.follow.as_ref()?;
        Some(follow.ended.map_or_else(
            || {
                String::from(tr!(
                    "terminal.follow_tabs.following_background_command_read_only"
                ))
            },
            |ending| {
                tr!(
                    "terminal.follow_tabs.background_command",
                    verb = ending.verb()
                )
            },
        ))
    }

    /// Hint over the terminal area while the followed task runs and has printed nothing yet
    /// (`None` for other tabs, before the first frame, and once there is output).
    pub(super) fn empty_follow_hint(&self) -> Option<&'static str> {
        let follow = self.follow.as_ref()?;
        let has_output = follow.saw_output || self.frame.as_ref()?.has_output;
        no_output_hint(!follow.task_over, has_output)
    }

    /// Remembers that a follow tab showed output (called when a frame arrives).
    pub(super) const fn note_follow_output(&mut self) {
        if let Some(follow) = self.follow.as_mut() {
            follow.saw_output = true;
        }
    }
}

impl TerminalView {
    /// Reveals the panel with the tab that follows `followed`, opening it if needed.
    ///
    /// `ended` yields the task's final state; `None` means the task already ended, so the tab
    /// shows the output and finishes right away.
    pub fn follow_background_task(
        &mut self,
        followed: FollowedTask,
        ended: Option<Receiver<BackgroundTaskState>>,
        layout: TerminalLayoutProps,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.set_layout(layout);
        self.visible = true;
        self.refresh_char_width(window, cx);
        let grid = self.estimate_grid(window);
        self.error = None;
        let existing = self.tabs.iter().find_map(|tab| {
            let follow = tab.follow.as_ref().filter(|f| f.key == followed.key)?;
            // `tail` itself stopped (for example the file was unreadable) while the task runs.
            let restart = !tab.session.is_alive() && follow.ended.is_none();
            Some((tab.id, restart))
        });
        if let Some((id, restart)) = existing {
            if restart {
                match spawn_follower(&followed.output_file, grid, self.layout.terminal.scrollback) {
                    Ok(session) => {
                        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
                            tab.session = Arc::new(session);
                            tab.frame = None;
                            tab.last_grid = grid;
                        }
                    }
                    Err(err) => self.report_spawn_error(&err, cx),
                }
            }
            self.sync_grid_size(window, cx);
            self.start_poller(window, cx);
            self.select_tab(id, window, cx);
            return;
        }
        match spawn_follower(&followed.output_file, grid, self.layout.terminal.scrollback) {
            Ok(session) => {
                let project = self.layout.project_root.clone();
                let id = self.push_tab(followed.name.clone(), session, None, grid, project);
                let watch = Self::watch_task_end(id, ended, cx);
                if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
                    tab.follow = Some(FollowState {
                        key: followed.key,
                        name: followed.name,
                        ended: None,
                        task_over: false,
                        saw_output: false,
                        _watch: watch,
                    });
                }
                self.activate_new_session(id, window, cx);
            }
            Err(err) => self.report_spawn_error(&err, cx),
        }
        cx.notify();
    }

    /// Waits until the agent reports the task's end, then finishes the tab.
    fn watch_task_end(
        tab_id: u64,
        ended: Option<Receiver<BackgroundTaskState>>,
        cx: &Context<'_, Self>,
    ) -> Task<()> {
        cx.spawn(async move |this, cx| {
            let ending = match ended {
                // A closed channel means the agent is gone without saying how the task ended.
                Some(ended) => ended
                    .recv()
                    .await
                    .map_or(FollowEnding::Unknown, FollowEnding::from),
                None => FollowEnding::Unknown,
            };
            // Hides the "no output yet" hint right away, not only after the grace period.
            let _ = this.update(cx, |view, cx| {
                if let Some(follow) = view.follow_state_mut(tab_id) {
                    follow.task_over = true;
                    cx.notify();
                }
            });
            cx.background_executor().timer(FINAL_OUTPUT_GRACE).await;
            let Ok(Some(session)) = this.read_with(cx, |view, _| {
                view.tabs
                    .iter()
                    .find(|tab| tab.id == tab_id)
                    .map(|tab| Arc::clone(&tab.session))
            }) else {
                return;
            };
            session.hang_up();
            for _ in 0..EXIT_WAIT_STEPS {
                if !session.is_alive() {
                    break;
                }
                cx.background_executor().timer(EXIT_WAIT_STEP).await;
            }
            session.append_output(ended_notice(ending).as_bytes());
            let _ = this.update(cx, |view, cx| {
                if let Some(follow) = view.follow_state_mut(tab_id) {
                    follow.ended = Some(ending);
                    cx.notify();
                }
            });
        })
    }
}

impl TerminalView {
    fn follow_state_mut(&mut self, tab_id: u64) -> Option<&mut FollowState> {
        self.tabs
            .iter_mut()
            .find(|tab| tab.id == tab_id)
            .and_then(|tab| tab.follow.as_mut())
    }
}

/// Starts `tail` on the output file in a terminal of `grid` rows and columns.
fn spawn_follower(
    output_file: &std::path::Path,
    grid: (u16, u16),
    scrollback: usize,
) -> Result<TerminalSession, TerminalError> {
    TerminalSession::spawn_program_with_history(
        FOLLOW_PROGRAM,
        &follow_args(output_file),
        grid.0,
        grid.1,
        scrollback,
    )
}
