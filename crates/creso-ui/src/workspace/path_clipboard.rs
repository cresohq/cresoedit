//! Copy absolute / project-relative paths from Explorer and editor tab context menus.

use std::path::{Path, PathBuf};

use gpui_kit::{ClipboardItem, Context, Window};

use super::CresoWorkspace;
use crate::actions::{CopyAbsolutePath, CopyRelativePath};

/// Absolute filesystem path suitable for the clipboard (canonical when resolvable).
#[expect(
    clippy::disallowed_methods,
    reason = "legacy UI-thread I/O: realpath per copied path on the Copy Path action"
)]
pub(crate) fn absolute_path_text(path: &Path) -> String {
    path.canonicalize()
        .unwrap_or_else(|_| path.to_path_buf())
        .display()
        .to_string()
}

/// Path relative to `project_root` when possible; otherwise the absolute path.
#[expect(
    clippy::disallowed_methods,
    reason = "legacy UI-thread I/O: realpath per copied path on the Copy Path action"
)]
pub(crate) fn relative_path_text(path: &Path, project_root: Option<&Path>) -> String {
    if let Some(root) = project_root {
        if let Ok(rel) = path.strip_prefix(root) {
            return rel.display().to_string();
        }
        let absolute = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let root_canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        if let Ok(rel) = absolute.strip_prefix(&root_canon) {
            return rel.display().to_string();
        }
    }
    absolute_path_text(path)
}

fn join_path_texts(texts: impl IntoIterator<Item = String>) -> String {
    texts.into_iter().collect::<Vec<_>>().join("\n")
}

impl CresoWorkspace {
    pub(crate) fn set_path_copy_targets(&mut self, paths: Vec<PathBuf>) {
        self.explorer.path_copy_targets = paths;
    }

    /// First file targeted by the latest Explorer or tab context menu.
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
            if count == 1 {
                String::from("Copied relative path")
            } else {
                format!("Copied {count} relative paths")
            }
        } else if count == 1 {
            String::from("Copied path")
        } else {
            format!("Copied {count} paths")
        });
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_path_keeps_full_location() {
        let path = Path::new("/Users/dev/project/src/main.rs");
        assert_eq!(absolute_path_text(path), path.display().to_string());
    }

    #[test]
    fn relative_path_strips_project_root() {
        let root = Path::new("/Users/dev/project");
        let path = root.join("src/main.rs");
        assert_eq!(
            relative_path_text(&path, Some(root)),
            String::from("src/main.rs")
        );
    }

    #[test]
    fn relative_path_falls_back_outside_project() {
        let root = Path::new("/Users/dev/project");
        let path = Path::new("/tmp/notes.txt");
        assert_eq!(
            relative_path_text(path, Some(root)),
            absolute_path_text(path)
        );
        assert_eq!(relative_path_text(path, None), absolute_path_text(path));
    }

    #[test]
    fn join_path_texts_uses_newlines() {
        assert_eq!(
            join_path_texts([String::from("src/a.rs"), String::from("src/b.rs"),]),
            "src/a.rs\nsrc/b.rs"
        );
    }
}
