use std::fs;
use std::path::{Path, PathBuf};

use creso_kit::{Context, Window};

use crate::workspace::CresoWorkspace;

#[derive(Debug, PartialEq, Eq)]
enum LinkedPath {
    Editor(PathBuf),
    FileManager(PathBuf),
}

impl CresoWorkspace {
    pub(crate) fn open_agent_linked_path(
        &self,
        path: PathBuf,
        position: Option<(usize, usize)>,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let cwd = self.active_agent_cwd();
        let target = self
            .active_agent_session_id(cx)
            .and_then(|id| self.agent_session(id, cx))
            .and_then(|s| s.target.as_ref())
            .map(|t| t.path_root().to_owned());
        let root = self
            .explorer
            .tree
            .as_ref()
            .map(|tree| tree.root_path.clone());
        cx.spawn_in(window, async move |this, cx| {
            let (path, target, root) = cx
                .background_executor()
                .spawn(async move {
                    let path = map_target_link(path, target.as_deref(), &cwd);
                    let target = resolve_linked_path(&path, &cwd, root.as_deref());
                    (path, target, root)
                })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.explorer.tree.as_ref().map(|tree| &tree.root_path) != root.as_ref() {
                    return;
                }
                match target {
                    Some(LinkedPath::Editor(path)) => {
                        if let Some((line, column)) = position {
                            ws.open_file_at_location(path, line, column, window, cx);
                        } else {
                            crate::workspace::navigation::record_jump_origin(ws, cx);
                            ws.preview_file(path, true, None, window, cx);
                        }
                    }
                    Some(LinkedPath::FileManager(path)) => cx.reveal_path(&path),
                    None => {
                        ws.set_error(tr!(
                            "agents.linked_paths.could_not_find_linked_path",
                            path = path.display()
                        ));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "only called from background executor tasks or worker threads"
)]
fn resolve_linked_path(path: &Path, cwd: &Path, root: Option<&Path>) -> Option<LinkedPath> {
    if let Some(remote) = creso_ssh::path::linked(cwd, path) {
        // An unreachable host is reported when the file opens.
        return creso_projects::entry_exists(&remote).then_some(LinkedPath::Editor(remote));
    }
    let candidate = (!path.is_absolute()).then(|| cwd.join(path));
    let (path, metadata) = candidate
        .iter()
        .map(PathBuf::as_path)
        .chain(std::iter::once(path))
        .find_map(|candidate| {
            let metadata = fs::metadata(candidate).ok()?;
            (metadata.is_file() || metadata.is_dir()).then_some((candidate, metadata))
        })?;
    let absolute = std::path::absolute(path).ok()?;
    if metadata.is_file()
        && let Some(root) = root.and_then(|path| path.canonicalize().ok())
        && let Ok(canonical) = path.canonicalize()
        && canonical.starts_with(root)
    {
        return Some(LinkedPath::Editor(absolute));
    }
    Some(LinkedPath::FileManager(absolute))
}

fn map_target_link(path: PathBuf, target: Option<&Path>, cwd: &Path) -> PathBuf {
    if let Some(dir) = target
        && let Ok(relative) = path.strip_prefix(dir)
        && relative
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return cwd.join(relative);
    }
    path
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::{LinkedPath, resolve_linked_path};

    #[test]
    fn links_of_a_chat_on_an_ssh_host_open_in_the_editor() {
        let cwd = Path::new("ssh://devbox/srv/app");
        for link in ["src/main.rs", "/srv/app/src/main.rs"] {
            assert_eq!(
                resolve_linked_path(Path::new(link), cwd, Some(cwd)),
                Some(LinkedPath::Editor(
                    "ssh://devbox/srv/app/src/main.rs".into()
                ))
            );
        }
    }

    #[test]
    fn maps_only_paths_below_the_target() {
        let map = |p: &str| {
            super::map_target_link(p.into(), Some(Path::new("/work")), Path::new("/local"))
        };
        assert_eq!(map("/work/src/main.rs"), Path::new("/local/src/main.rs"));
        for path in ["/work-other/a", "/work/../x", "src/a"] {
            assert_eq!(map(path), Path::new(path));
        }
    }

    #[test]
    fn opens_workspace_files_and_reveals_app_bundles_and_external_files() -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("workspace");
        let bundle = root.join("dist/CresoEdit.app");
        let source = root.join("main.rs");
        let external = temp.path().join("workspace-copy/main.rs");
        fs::create_dir_all(&bundle)?;
        fs::create_dir_all(temp.path().join("workspace-copy"))?;
        fs::write(&source, "")?;
        fs::write(&external, "")?;

        assert_eq!(
            resolve_linked_path(Path::new("main.rs"), &root, Some(&root)),
            Some(LinkedPath::Editor(source.clone()))
        );
        assert_eq!(
            resolve_linked_path(&bundle, &root, Some(&root)),
            Some(LinkedPath::FileManager(bundle.clone()))
        );
        assert_eq!(
            resolve_linked_path(&external, &root, Some(&root)),
            Some(LinkedPath::FileManager(external))
        );
        assert_eq!(
            resolve_linked_path(&source, &root, None),
            Some(LinkedPath::FileManager(source.clone()))
        );
        assert_eq!(
            resolve_linked_path(&root.join("missing"), &root, Some(&root)),
            None
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn reveals_a_link_to_a_file_outside_the_workspace() -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("workspace");
        let external = temp.path().join("external.txt");
        let link = root.join("link.txt");
        fs::create_dir(&root)?;
        fs::write(&external, "")?;
        std::os::unix::fs::symlink(&external, &link)?;

        assert_eq!(
            resolve_linked_path(&link, &root, Some(&root)),
            Some(LinkedPath::FileManager(link.clone()))
        );
        Ok(())
    }
}
