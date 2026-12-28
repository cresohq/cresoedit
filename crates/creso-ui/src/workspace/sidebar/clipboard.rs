//! Copy and paste commands for the project file tree.

use std::path::{Path, PathBuf};

use creso_kit::{ClipboardEntry, ClipboardItem, Context, Image, Window};
use creso_projects::{ProjectError, import_bytes_into_dir, import_entry_into_dir};

use super::{CresoWorkspace, SidebarUndoOp, sidebar_drop_destination};
use crate::actions::{SidebarCopySelected, SidebarPasteFiles};
use crate::clipboard::{clipboard_paths, holds_copied_files, read_clipboard, write_files};

enum ExplorerPaste {
    Files(Vec<PathBuf>),
    Image(Image),
}

impl ExplorerPaste {
    fn from_clipboard(item: ClipboardItem, copied_paths: &[PathBuf]) -> Option<Self> {
        let paths = clipboard_paths(&item).cloned().collect::<Vec<_>>();
        if !paths.is_empty() {
            return Some(Self::Files(paths));
        }
        let text_matches_copy = holds_copied_files(&item, copied_paths);
        let image = item.into_entries().find_map(|entry| match entry {
            ClipboardEntry::Image(image) if !image.bytes.is_empty() => Some(image),
            _ => None,
        });
        image
            .map(Self::Image)
            .or_else(|| text_matches_copy.then(|| Self::Files(copied_paths.to_vec())))
    }

    fn import(
        self,
        target: &Path,
        root: &Path,
        created: &mut Vec<PathBuf>,
    ) -> Result<(), ProjectError> {
        match self {
            Self::Files(paths) => {
                for path in paths {
                    created.push(import_entry_into_dir(&path, target, root)?);
                }
            }
            Self::Image(image) => {
                let name = format!("Screenshot.{}", image.format.extension());
                created.push(import_bytes_into_dir(&image.bytes, &name, target, root)?);
            }
        }
        Ok(())
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "only called from background executor tasks or worker threads"
)]
fn paste_destination(root: &Path, selection: Option<&Path>) -> PathBuf {
    selection.map_or_else(
        || root.to_path_buf(),
        |path| {
            let is_dir = std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir());
            sidebar_drop_destination(path, is_dir)
        },
    )
}

impl CresoWorkspace {
    pub(in crate::workspace) fn on_sidebar_copy(
        &mut self,
        _: &SidebarCopySelected,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let paths = self.collect_selected_sidebar_paths();
        if paths.is_empty() {
            return;
        }
        write_files(cx, &paths);
        let count = paths.len();
        self.explorer.file_clipboard = paths;
        let paste = crate::actions::shortcut_text("{sidebar_paste}");
        self.set_info(tr_n!(
            "explorer.clipboard.copied_items_right_click_to_paste",
            count,
            paste
        ));
        cx.notify();
    }

    pub(crate) fn on_sidebar_paste(
        &mut self,
        _: &SidebarPasteFiles,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(root) = self
            .explorer
            .tree
            .as_ref()
            .map(|tree| tree.root_path.clone())
        else {
            return;
        };
        let Some(paste) = read_clipboard(cx)
            .and_then(|item| ExplorerPaste::from_clipboard(item, &self.explorer.file_clipboard))
        else {
            self.set_info(tr!(
                "explorer.clipboard.the_clipboard_does_not_contain_files"
            ));
            cx.notify();
            return;
        };

        let selection = self.explorer.focused_tree_path.clone();
        let project_root = root.clone();
        cx.spawn_in(window, async move |this, cx| {
            let (target, created, result) = cx
                .background_executor()
                .spawn(async move {
                    let target = paste_destination(&root, selection.as_deref());
                    let mut created = Vec::new();
                    let result = paste.import(&target, &root, &mut created);
                    (target, created, result)
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if ws
                    .explorer
                    .tree
                    .as_ref()
                    .is_none_or(|tree| tree.root_path != project_root)
                {
                    return;
                }
                let count = created.len();
                if count > 0 {
                    ws.push_sidebar_undo(SidebarUndoOp::Created(created));
                    ws.explorer.expanded_dirs.insert(target);
                    ws.refresh_active_project(window, cx);
                }
                match result {
                    Ok(()) => ws.set_info(tr_n!("explorer.clipboard.pasted_items", count)),
                    Err(err) if count > 0 => {
                        ws.set_error(tr!(
                            "explorer.clipboard.pasted_items_before_an_error",
                            count,
                            err
                        ));
                    }
                    Err(err) => ws.set_error(tr!("explorer.clipboard.paste_failed", err)),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use creso_kit::{ExternalPaths, ImageFormat};

    use super::*;
    use crate::clipboard::{files_item, paths_as_text};

    #[test]
    fn explorer_paste_uses_the_current_clipboard() {
        let copied = [PathBuf::from("/repo/old.txt")];
        let finder = PathBuf::from("/outside/report.txt");
        let item = ClipboardItem {
            entries: vec![ClipboardEntry::ExternalPaths(ExternalPaths(
                std::iter::once(finder.clone()).collect(),
            ))],
        };
        assert!(matches!(
            ExplorerPaste::from_clipboard(item, &copied),
            Some(ExplorerPaste::Files(paths)) if paths == [finder]
        ));
        let text = ClipboardItem::new_string("unrelated path or text".into());
        assert!(ExplorerPaste::from_clipboard(text, &copied).is_none());
        let text = ClipboardItem::new_string(paths_as_text(&copied));
        assert!(matches!(
            ExplorerPaste::from_clipboard(text, &copied),
            Some(ExplorerPaste::Files(paths)) if paths == copied
        ));
        let copied = [PathBuf::from("/repo/a.txt"), PathBuf::from("/repo/docs")];
        assert!(matches!(
            ExplorerPaste::from_clipboard(files_item(&copied), &[]),
            Some(ExplorerPaste::Files(paths)) if paths == copied
        ));
    }

    #[test]
    fn explorer_paste_saves_a_screenshot_next_to_the_selected_file()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let folder = root.join("docs");
        fs::create_dir(&folder)?;
        let file = folder.join("README.md");
        fs::write(&file, "# Docs")?;
        assert_eq!(paste_destination(root, None), root);
        assert_eq!(paste_destination(root, Some(&folder)), folder);
        let target = paste_destination(root, Some(&file));
        assert_eq!(target, folder);

        let image = Image::from_bytes(ImageFormat::Png, vec![1, 2, 3]);
        let item = ClipboardItem::new_image(&image);
        let paste = ExplorerPaste::from_clipboard(item, &[file]).ok_or("missing image")?;
        let mut created = Vec::new();
        paste.import(&target, root, &mut created)?;
        assert_eq!(created, [folder.canonicalize()?.join("Screenshot.png")]);
        assert_eq!(fs::read(folder.join("Screenshot.png"))?, image.bytes);
        Ok(())
    }

    #[test]
    fn explorer_paste_records_the_files_copied_before_a_failure()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("repo");
        fs::create_dir(&root)?;
        let source = temp.path().join("notes.txt");
        fs::write(&source, "Finder notes")?;

        let paste = ExplorerPaste::Files(vec![source, temp.path().join("missing.txt")]);
        let mut created = Vec::new();
        assert!(paste.import(&root, &root, &mut created).is_err());
        assert_eq!(created, [root.canonicalize()?.join("notes.txt")]);
        assert_eq!(fs::read_to_string(root.join("notes.txt"))?, "Finder notes");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn paste_destination_does_not_follow_directory_symlinks()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("repo");
        let real_dir = root.join("docs");
        let outside_dir = temp.path().join("outside");
        fs::create_dir_all(&real_dir)?;
        fs::create_dir_all(&outside_dir)?;
        let internal_link = root.join("docs_link");
        let external_link = root.join("outside_link");
        std::os::unix::fs::symlink(&real_dir, &internal_link)?;
        std::os::unix::fs::symlink(&outside_dir, &external_link)?;
        assert_eq!(paste_destination(&root, Some(&internal_link)), root);
        assert_eq!(paste_destination(&root, Some(&external_link)), root);
        Ok(())
    }
}
