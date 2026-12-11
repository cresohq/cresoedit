//! Open a system or integrated terminal at a chosen working directory.

use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;

use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{Context, Pixels, Point, Window};
use tracing::warn;

use super::CresoWorkspace;
use crate::actions::{OpenExternalTerminal, OpenIntegratedTerminal};

/// Directory a terminal should start in for a file-tree entry.
pub(crate) fn terminal_cwd_for_entry(path: &Path, is_dir: bool) -> PathBuf {
    if is_dir {
        return path.to_path_buf();
    }
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        Some(_) => PathBuf::from("."),
        None => path.to_path_buf(),
    }
}

/// Builds the macOS `open -a Terminal <cwd>` command used for external terminals.
#[cfg(target_os = "macos")]
pub(crate) fn mac_open_terminal_command(cwd: &Path) -> Command {
    let mut command = Command::new("open");
    creso_core::child_env::sanitize(&mut command);
    command.arg("-a").arg("Terminal").arg(cwd);
    command
}

#[cfg(target_os = "macos")]
fn spawn_external_terminal(cwd: &Path) -> Result<(), String> {
    mac_open_terminal_command(cwd)
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("Could not open Terminal.app ({err})"))
}

#[cfg(not(target_os = "macos"))]
mod linux;

#[cfg(not(target_os = "macos"))]
fn spawn_external_terminal(cwd: &Path) -> Result<(), String> {
    linux::spawn_external_terminal(cwd).map(|program| {
        tracing::debug!(program, "opened external terminal");
    })
}

impl CresoWorkspace {
    pub(crate) fn set_launch_terminal_cwd(&mut self, cwd: PathBuf) {
        self.explorer.launch_terminal_cwd = Some(cwd);
    }

    fn launch_terminal_cwd(&self) -> Option<PathBuf> {
        self.explorer.launch_terminal_cwd.clone()
    }

    /// Shows External / Integrated Terminal actions for a known working directory.
    pub(crate) fn open_terminal_launch_context_menu(
        &mut self,
        cwd: PathBuf,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.set_launch_terminal_cwd(cwd);
        NativeMenu::new()
            .menu(
                "Open in Integrated Terminal",
                Box::new(OpenIntegratedTerminal),
            )
            .menu("Open in External Terminal", Box::new(OpenExternalTerminal))
            .show(position, window, cx);
    }

    pub(in crate::workspace) fn on_open_external_terminal(
        &mut self,
        _: &OpenExternalTerminal,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(cwd) = self.launch_terminal_cwd() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { spawn_external_terminal(&cwd) })
                .await;
            let _ = this.update(cx, |ws, cx| {
                match result {
                    Ok(()) => ws.set_info("Opened external Terminal"),
                    Err(err) => {
                        warn!(%err, "external terminal open failed");
                        ws.set_error(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn on_open_integrated_terminal(
        &mut self,
        _: &OpenIntegratedTerminal,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(cwd) = self.launch_terminal_cwd() else {
            return;
        };
        self.open_integrated_terminal_at(cwd, window, cx);
    }

    /// Opens the bottom terminal panel with a new shell tab rooted at `cwd`.
    pub(crate) fn open_integrated_terminal_at(
        &mut self,
        cwd: PathBuf,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let props = self.terminal_layout_props();
        self.terminal_open = true;
        self.terminal.update(cx, |term, cx| {
            term.open_new_tab_at(cwd, props, window, cx);
        });
        self.set_info("Opened integrated terminal");
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_cwd_uses_directory_itself() {
        let dir = Path::new("/repo/src");
        assert_eq!(
            terminal_cwd_for_entry(dir, true),
            PathBuf::from("/repo/src")
        );
    }

    #[test]
    fn terminal_cwd_uses_parent_for_files() {
        let file = Path::new("/repo/src/main.rs");
        assert_eq!(
            terminal_cwd_for_entry(file, false),
            PathBuf::from("/repo/src")
        );
    }

    #[test]
    fn terminal_cwd_uses_dot_for_basename_only_files() {
        let file = Path::new("README.md");
        assert_eq!(terminal_cwd_for_entry(file, false), PathBuf::from("."));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_open_terminal_targets_terminal_app() {
        let cwd = Path::new("/Users/dev/project");
        let command = mac_open_terminal_command(cwd);
        assert_eq!(command.get_program(), "open");
        let args: Vec<_> = command
            .get_args()
            .map(std::ffi::OsStr::to_string_lossy)
            .map(std::borrow::Cow::into_owned)
            .collect();
        assert_eq!(
            args,
            vec![
                String::from("-a"),
                String::from("Terminal"),
                String::from("/Users/dev/project"),
            ]
        );
    }
}
