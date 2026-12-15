//! What a panel asks the host to do: open a file, or run an input in one of its own editor tabs.

use std::path::{Component, Path, PathBuf};

use creso_extensions::ui::HostAction;
use gpui_kit::{Context, Window};

use super::model::ViewKey;
use crate::workspace::CresoWorkspace;
use crate::workspace::custom_editor::workspace::run_extension_input;

/// `raw` as a path inside the project `root`: relative paths are joined to it, absolute ones
/// must start with it. Paths with `..` are refused, so an extension cannot leave the project.
pub(super) fn resolve_in_project(root: &Path, raw: &str) -> Option<PathBuf> {
    let path = Path::new(raw);
    if path
        .components()
        .any(|part| matches!(part, Component::ParentDir))
    {
        return None;
    }
    let full = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    full.starts_with(root).then_some(full)
}

/// Carries out `action` of the panel `owner`. Problems show in the status bar.
pub(super) fn run(
    ws: &mut CresoWorkspace,
    owner: &ViewKey,
    action: &HostAction,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(root) = ws.explorer.root_path().map(Path::to_path_buf) else {
        ws.set_error(format!("{}: no project is open", owner.extension));
        return;
    };
    let (raw, input) = match action {
        HostAction::OpenFile { path } => (path, None),
        HostAction::EditorInput { path, input } => (path, Some(input)),
    };
    let Some(path) = resolve_in_project(&root, raw) else {
        ws.set_error(format!(
            "{}: the file is outside the project",
            owner.extension
        ));
        return;
    };
    match input {
        None => ws.open_file_at_location(path, 1, 1, window, cx),
        Some(input) => {
            if let Err(message) =
                run_extension_input(ws, &owner.extension, &path, input.clone(), cx)
            {
                ws.set_info(format!("{}: {message}", owner.extension));
            }
        }
    }
}

#[cfg(test)]
mod tests;
