//! What a panel asks the host to do: open a file or a web page, or run an input in one of its
//! own editor tabs.

use std::path::{Component, Path, PathBuf};

use creso_extensions::ui::HostAction;
use creso_kit::{Context, Window};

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
    let full = if path.is_absolute() || creso_ssh::is_remote(path) {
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
    match action {
        HostAction::OpenFile { path } => {
            open_file(ws, &owner.extension, path, (None, None), window, cx);
        }
        HostAction::EditorInput { path, input } => {
            let Some(path) = project_file(ws, &owner.extension, path) else {
                return;
            };
            if let Err(message) =
                run_extension_input(ws, &owner.extension, &path, input.clone(), cx)
            {
                ws.set_info(format!("{}: {message}", owner.extension));
            }
        }
        HostAction::OpenUrl { url } => cx.open_url(url),
        _ => {
            tracing::warn!(extension = %owner.extension, "ignored an unsupported panel action");
            ws.set_info(tr!(
                "extensions.host_action.this_action_needs_a_newer_cresoedit",
                extension = owner.extension
            ));
        }
    }
}

/// Opens the project file `raw` for `extension` at a line and column counted from 1. Problems
/// show in the status bar.
pub(in crate::workspace::extensions) fn open_file(
    ws: &mut CresoWorkspace,
    extension: &str,
    raw: &str,
    (line, column): (Option<u32>, Option<u32>),
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let position = |value: Option<u32>| {
        value
            .and_then(|value| usize::try_from(value).ok())
            .unwrap_or(1)
    };
    if let Some(path) = project_file(ws, extension, raw) {
        ws.open_file_at_location(path, position(line), position(column), window, cx);
    }
}

/// `raw` as a file of the open project. Says in the status bar why it is none.
fn project_file(ws: &mut CresoWorkspace, extension: &str, raw: &str) -> Option<PathBuf> {
    let Some(root) = ws.explorer.root_path() else {
        ws.set_error(tr!("extensions.host_action.no_project_is_open", extension));
        return None;
    };
    let path = resolve_in_project(root, raw);
    if path.is_none() {
        ws.set_error(tr!(
            "extensions.host_action.the_file_is_outside_the_project",
            extension
        ));
    }
    path
}

#[cfg(test)]
mod tests;
