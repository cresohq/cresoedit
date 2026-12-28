//! Prepare terminal frames on the background executor for the visible tab.

use std::sync::Arc;
use std::time::Duration;

use creso_kit::{Context, Window};
use creso_terminal::{TerminalSession, TerminalSnapshot};

use super::urls::{TerminalUrlHit, urls_in_row};
use super::{TerminalTab, TerminalView};

/// Bound display work even when programs continuously fill the PTY.
const FRAME_INTERVAL: Duration = Duration::from_millis(33);

pub(super) struct TerminalFrame {
    pub(super) snapshot: TerminalSnapshot,
    links: Vec<Vec<TerminalUrlHit>>,
    /// Whether the terminal shows any output yet (see [`TerminalSnapshot::has_output`]).
    pub(super) has_output: bool,
}

impl TerminalFrame {
    fn capture(session: &TerminalSession) -> Self {
        let snapshot = session.snapshot();
        let links = snapshot
            .rows
            .iter()
            .map(|row| urls_in_row(&row.plain_text(), &row.cells))
            .collect();
        let has_output = snapshot.has_output();
        Self {
            snapshot,
            links,
            has_output,
        }
    }

    pub(super) fn links_on_row(&self, row: usize) -> &[TerminalUrlHit] {
        self.links.get(row).map_or(&[], Vec::as_slice)
    }
}

impl TerminalView {
    pub(super) fn active_frame(&self) -> Option<&TerminalFrame> {
        self.active_tab()?.frame.as_ref()
    }

    pub(super) fn start_poller(&mut self, window: &Window, cx: &Context<'_, Self>) {
        if self.poll_task.is_some() {
            return;
        }
        self.poll_task = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                let request = this.read_with(cx, |view, _| {
                    if !view.visible {
                        return None;
                    }
                    let tab = view.active_tab()?;
                    let revision = tab.session.revision();
                    let current = tab
                        .frame
                        .as_ref()
                        .is_some_and(|frame| frame.snapshot.revision == revision);
                    (!current).then(|| (tab.id, Arc::clone(&tab.session)))
                });
                match request {
                    Err(_) => break,
                    Ok(None) => {
                        // Background task tabs ending only change their label in the strip.
                        let ended = this.read_with(cx, |view, _| {
                            view.visible && view.tabs.iter().any(TerminalTab::task_ended_unseen)
                        });
                        if matches!(ended, Ok(true))
                            && this
                                .update(cx, |view, cx| {
                                    if view.sync_task_liveness() {
                                        cx.notify();
                                    }
                                })
                                .is_err()
                        {
                            break;
                        }
                    }
                    Ok(Some((tab_id, session))) => {
                        let frame = cx
                            .background_executor()
                            .spawn(async move { TerminalFrame::capture(&session) })
                            .await;
                        if this
                            .update(cx, |view, cx| view.present_frame(tab_id, frame, cx))
                            .is_err()
                        {
                            break;
                        }
                    }
                }
                // Only an open find bar with a query asks for this (see `find_refresh_due`).
                if matches!(
                    this.read_with(cx, |view, _| view.find_refresh_due()),
                    Ok(true)
                ) && this.update(cx, |view, cx| view.refresh_find(cx)).is_err()
                {
                    break;
                }
                cx.background_executor().timer(FRAME_INTERVAL).await;
            }
        }));
    }

    fn present_frame(&mut self, tab_id: u64, frame: TerminalFrame, cx: &mut Context<'_, Self>) {
        if !self.visible || self.active_tab_id != Some(tab_id) {
            return;
        }
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == tab_id) else {
            return;
        };
        if frame.has_output {
            tab.note_follow_output();
        }
        tab.frame = Some(frame);
        if !self.selecting {
            self.selection = None;
        }
        self.sync_task_liveness();
        cx.notify();
    }
}
