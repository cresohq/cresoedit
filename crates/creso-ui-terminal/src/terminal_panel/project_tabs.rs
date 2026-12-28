//! Terminal tabs belong to the project they were opened in: switching projects shows only the
//! tabs of the new one, while the others keep running until their project is active again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use creso_kit::{Context, Window};
use creso_terminal::TerminalSession;

use super::{TerminalLayoutProps, TerminalTab, TerminalView, mouse_report};

/// The tab last shown in each project that is not active.
#[derive(Debug, Default)]
pub(super) struct LastActiveTabs(HashMap<PathBuf, u64>);

impl LastActiveTabs {
    /// Remembers `tab_id` as the tab to show when `project` becomes active again.
    pub(super) fn remember(&mut self, project: &Path, tab_id: u64) {
        self.0.insert(project.to_path_buf(), tab_id);
    }

    fn follow_folder_move(&mut self, moved: &creso_core::FolderMove) {
        self.0 = std::mem::take(&mut self.0)
            .into_iter()
            .map(|(project, tab)| (moved.rebase(&project).unwrap_or(project), tab))
            .collect();
    }

    /// The tab to show for `project`, given the ids of its tabs: the one shown last if it is
    /// still open, else the newest (`None` without tabs).
    fn take(&mut self, project: Option<&Path>, open: &[u64]) -> Option<u64> {
        project
            .and_then(|project| self.0.remove(project))
            .filter(|id| open.contains(id))
            .or_else(|| open.last().copied())
    }
}

impl TerminalTab {
    pub(super) fn belongs_to(&self, project: Option<&Path>) -> bool {
        self.project.as_deref() == project
    }
}

impl TerminalView {
    /// Keeps the tabs of a project whose folder was renamed. Their shells keep running.
    pub fn follow_folder_move(&mut self, moved: &creso_core::FolderMove) {
        for project in self.tabs.iter_mut().filter_map(|tab| tab.project.as_mut()) {
            moved.apply(project);
        }
        self.last_active.follow_folder_move(moved);
        // The tabs shown now stay shown, without a switch to another project.
        if let Some(project) = &mut self.layout.project_root {
            moved.apply(project);
        }
    }

    /// Tabs of the active project, in strip order.
    pub(super) fn project_tabs(&self) -> impl Iterator<Item = &TerminalTab> {
        let project = self.layout.project_root.as_deref();
        self.tabs.iter().filter(move |tab| tab.belongs_to(project))
    }

    /// Takes over the workspace's layout. Returns `true` when it names another project, whose
    /// tabs are shown from now on.
    pub(super) fn set_layout(&mut self, layout: TerminalLayoutProps) -> bool {
        let previous = std::mem::replace(&mut self.layout, layout).project_root;
        if previous == self.layout.project_root {
            return false;
        }
        match (&previous, self.active_tab_id) {
            (Some(project), Some(active)) => self.last_active.remember(project, active),
            (Some(_), None) => {}
            // Shells opened before any project would be out of reach: the first project gets them.
            (None, _) => {
                for tab in self.tabs.iter_mut().filter(|tab| tab.project.is_none()) {
                    tab.project.clone_from(&self.layout.project_root);
                }
            }
        }
        let open: Vec<u64> = self.project_tabs().map(|tab| tab.id).collect();
        self.active_tab_id = match (previous, self.active_tab_id) {
            (None, Some(active)) => Some(active),
            _ => self
                .last_active
                .take(self.layout.project_root.as_deref(), &open),
        };
        self.clear_selection();
        self.mouse_report = mouse_report::MouseReport::default();
        self.error = None;
        true
    }

    /// Gives the visible panel a shell in a project that has no tab yet. The focus stays where
    /// it is: the user switched projects and did not ask for the terminal.
    pub(super) fn ensure_project_tab(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        if self.active_tab_id.is_none() {
            self.active_tab_id = self.spawn_shell(None, window, cx);
        }
        self.start_poller(window, cx);
    }

    /// Starts a shell at `cwd`, falling back to the project root / process cwd, in a new tab
    /// that is not shown yet. Returns the tab's id, or `None` after reporting the error.
    pub(super) fn spawn_shell(
        &mut self,
        cwd: Option<PathBuf>,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> Option<u64> {
        let project = self.layout.project_root.clone();
        let cwd = cwd
            .or_else(|| project.clone())
            .or_else(|| std::env::current_dir().ok());
        self.refresh_char_width(window, cx);
        let (rows, cols) = self.estimate_grid(window);
        self.error = None;

        let env = project
            .as_deref()
            .map_or_else(Vec::new, |root| (self.host.shell_environment)(cx, root));
        match TerminalSession::spawn_shell(
            cwd.as_deref(),
            rows,
            cols,
            &env,
            &self.layout.shell,
            self.layout.terminal.scrollback,
        ) {
            Ok(session) => {
                let label = String::from(tr!("terminal.project_tabs.terminal"));
                Some(self.push_tab(label, session, None, (rows, cols), project))
            }
            Err(err) => {
                self.report_spawn_error(&err, cx);
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_shows_the_tab_it_showed_last() {
        let mut last = LastActiveTabs::default();
        last.remember(Path::new("/a"), 1);
        last.remember(Path::new("/b"), 5);
        assert_eq!(last.take(Some(Path::new("/a")), &[1, 2]), Some(1));
        assert_eq!(last.take(Some(Path::new("/b")), &[4, 5, 6]), Some(5));
    }

    #[test]
    fn a_closed_tab_falls_back_to_the_newest() {
        let mut last = LastActiveTabs::default();
        last.remember(Path::new("/a"), 1);
        assert_eq!(last.take(Some(Path::new("/a")), &[2, 3]), Some(3));
    }

    #[test]
    fn a_project_without_tabs_shows_none() {
        let mut last = LastActiveTabs::default();
        last.remember(Path::new("/a"), 1);
        assert_eq!(last.take(Some(Path::new("/b")), &[]), None);
        assert_eq!(last.take(Some(Path::new("/a")), &[]), None);
    }
}
