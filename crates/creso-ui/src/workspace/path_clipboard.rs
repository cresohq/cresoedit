//! Copy absolute / project-relative paths and Reveal in Finder from the Explorer, editor tab,
//! and Git Changes context menus, and `path:line` locations from the editor gutter.

use std::path::{Path, PathBuf};

use creso_core::{Document, DocumentId};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{Action, ClipboardItem, Context, Window};

use super::CresoWorkspace;
use crate::actions::{CopyAbsolutePath, CopyRelativePath, SidebarRevealInFinder};

/// Menu label for showing an entry in the system file manager.
const REVEAL_LABEL: creso_i18n::Key = if cfg!(target_os = "macos") {
    tr_key!("workspace.path_clipboard.reveal_in_finder")
} else if cfg!(windows) {
    tr_key!("workspace.path_clipboard.show_in_file_explorer")
} else {
    tr_key!("workspace.path_clipboard.show_in_file_manager")
};

/// Appends Copy Path, Copy Relative Path, and Reveal in Finder / Show in File Manager, acting on
/// the targets set with [`CresoWorkspace::set_path_menu_targets`].
pub(crate) fn add_path_items(menu: NativeMenu) -> NativeMenu {
    menu.menu(
        tr!("workspace.path_clipboard.copy_path"),
        Box::new(CopyAbsolutePath),
    )
    .menu(
        tr!("workspace.path_clipboard.copy_relative_path"),
        Box::new(CopyRelativePath),
    )
    .menu(REVEAL_LABEL.text(), Box::new(SidebarRevealInFinder))
}

/// Copies the location of a gutter line (`path:line`) of an open document.
#[derive(Action, Clone, Debug, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub(crate) struct CopyPathWithLine {
    pub(crate) doc_id: DocumentId,
    /// One-based logical line.
    pub(crate) line: usize,
    /// Project-relative instead of absolute path.
    pub(crate) relative: bool,
}

/// Absolute filesystem path suitable for the clipboard (canonical when resolvable).
#[expect(
    clippy::disallowed_methods,
    reason = "legacy UI-thread I/O: realpath per copied path on the Copy Path action"
)]
pub(crate) fn absolute_path_text(path: &Path) -> String {
    absolute_text_with(path, |p| {
        p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
    })
}

/// Path relative to `project_root` when possible; otherwise the absolute path.
#[expect(
    clippy::disallowed_methods,
    reason = "legacy UI-thread I/O: realpath per copied path on the Copy Path action"
)]
pub(crate) fn relative_path_text(path: &Path, project_root: Option<&Path>) -> String {
    relative_text_with(path, project_root, |p| {
        p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
    })
}

/// `path` as `canonicalize` resolves it.
fn absolute_text_with(path: &Path, canonicalize: impl Fn(&Path) -> PathBuf) -> String {
    creso_ssh::path::plain(&canonicalize(path))
}

/// `path` relative to `project_root`, also when only their resolved forms share the prefix;
/// otherwise the resolved absolute path.
fn relative_text_with(
    path: &Path,
    project_root: Option<&Path>,
    canonicalize: impl Fn(&Path) -> PathBuf,
) -> String {
    if let Some(root) = project_root {
        if let Ok(rel) = path.strip_prefix(root) {
            return rel.display().to_string();
        }
        let absolute = canonicalize(path);
        let root_canon = canonicalize(root);
        if let Ok(rel) = absolute.strip_prefix(&root_canon) {
            return rel.display().to_string();
        }
        return creso_ssh::path::plain(&absolute);
    }
    absolute_text_with(path, canonicalize)
}

/// `path_text:line`, the location form editors, terminals and agents understand.
fn with_line(path_text: &str, line: usize) -> String {
    format!("{path_text}:{line}")
}

/// Clipboard text for line `line` (one-based) of `path`, absolute or relative to `project_root`.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn resolve_line_location(
    path: &Path,
    project_root: Option<&Path>,
    line: usize,
    relative: bool,
) -> String {
    let canonicalize = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let text = if relative {
        relative_text_with(path, project_root, canonicalize)
    } else {
        absolute_text_with(path, canonicalize)
    };
    with_line(&text, line)
}

fn join_path_texts(texts: impl IntoIterator<Item = String>) -> String {
    texts.into_iter().collect::<Vec<_>>().join("\n")
}

impl CresoWorkspace {
    /// Sets the files the path items of a context menu act on: `paths` for Copy Path and Copy
    /// Relative Path, `reveal` for Reveal in Finder.
    pub(crate) fn set_path_menu_targets(&mut self, paths: Vec<PathBuf>, reveal: Option<PathBuf>) {
        self.explorer.path_copy_targets = paths;
        self.explorer.reveal_target = reveal;
    }

    /// First file targeted by the latest Explorer, tab, or Git Changes context menu.
    pub(crate) fn context_menu_path(&self) -> Option<PathBuf> {
        self.explorer.path_copy_targets.first().cloned()
    }

    pub(in crate::workspace) fn on_copy_absolute_path(
        &mut self,
        _: &CopyAbsolutePath,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.copy_path_targets(false, cx);
    }

    pub(in crate::workspace) fn on_copy_relative_path(
        &mut self,
        _: &CopyRelativePath,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.copy_path_targets(true, cx);
    }

    fn copy_path_targets(&mut self, relative: bool, cx: &mut Context<'_, Self>) {
        let paths = self.explorer.path_copy_targets.clone();
        if paths.is_empty() {
            return;
        }
        let project_root = self
            .explorer
            .tree
            .as_ref()
            .map(|tree| tree.root_path.as_path());
        let text = if relative {
            join_path_texts(
                paths
                    .iter()
                    .map(|path| relative_path_text(path, project_root)),
            )
        } else {
            join_path_texts(paths.iter().map(|path| absolute_path_text(path)))
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        let count = paths.len();
        self.set_info(if relative {
            tr_n!("workspace.path_clipboard.copied_relative_paths", count)
        } else {
            tr_n!("workspace.path_clipboard.copied_paths", count)
        });
        cx.notify();
    }

    pub(in crate::workspace) fn on_reveal_in_finder(
        &mut self,
        _: &SidebarRevealInFinder,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(path) = &self.explorer.reveal_target {
            cx.reveal_path(path);
        }
    }

    pub(in crate::workspace) fn on_copy_path_with_line(
        &mut self,
        action: &CopyPathWithLine,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(path) = self
            .tabs
            .document(action.doc_id)
            .and_then(Document::path)
            .map(Path::to_path_buf)
        else {
            return;
        };
        let project_root = self
            .explorer
            .tree
            .as_ref()
            .map(|tree| tree.root_path.clone());
        let CopyPathWithLine { line, relative, .. } = *action;
        cx.spawn(async move |this, cx| {
            let text = cx
                .background_executor()
                .spawn(async move {
                    resolve_line_location(&path, project_root.as_deref(), line, relative)
                })
                .await;
            let _ = this.update(cx, |ws, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                ws.set_info(String::from(if relative {
                    tr!("workspace.path_clipboard.copied_relative_path_with_line")
                } else {
                    tr!("workspace.path_clipboard.copied_path_with_line")
                }));
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;
