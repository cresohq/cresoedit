//! The project folder that is being renamed right now. While its chats, history, and settings
//! move along, nothing may open, load, or save under its old or new path.

use std::path::{Path, PathBuf};

use creso_kit::{App, Global, Subscription};

/// Only exists while a project folder is being renamed.
#[derive(Debug)]
struct MovingFolder {
    from: PathBuf,
    to: PathBuf,
}

impl Global for MovingFolder {}

impl MovingFolder {
    fn covers(&self, path: &Path) -> bool {
        path.starts_with(&self.from) || path.starts_with(&self.to)
    }
}

/// Marks the folder at `from` as moving to `to`. Returns `false` while another folder moves.
pub fn begin(from: PathBuf, to: PathBuf, cx: &mut App) -> bool {
    if cx.has_global::<MovingFolder>() {
        return false;
    }
    cx.set_global(MovingFolder { from, to });
    true
}

/// The folder is at its final path.
pub fn end(cx: &mut App) {
    if cx.has_global::<MovingFolder>() {
        cx.remove_global::<MovingFolder>();
    }
}

/// The folder that is being renamed: its old and its new path.
pub fn current(cx: &App) -> Option<(PathBuf, PathBuf)> {
    let folder = cx.try_global::<MovingFolder>()?;
    Some((folder.from.clone(), folder.to.clone()))
}

/// Calls `then` whenever a folder starts or ends to move.
pub fn observe(cx: &mut App, then: impl FnMut(&mut App) + 'static) -> Subscription {
    cx.observe_global::<MovingFolder>(then)
}

/// Whether `path` is in the folder that is being renamed, under its old or its new name.
pub fn is_moving(path: &Path, cx: &App) -> bool {
    cx.try_global::<MovingFolder>()
        .is_some_and(|folder| folder.covers(path))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::MovingFolder;

    #[test]
    fn both_names_of_the_folder_are_blocked() {
        let folder = MovingFolder {
            from: PathBuf::from("/code/app"),
            to: PathBuf::from("/code/shop"),
        };
        assert!(folder.covers(Path::new("/code/app")));
        assert!(folder.covers(Path::new("/code/app/nested")));
        assert!(folder.covers(Path::new("/code/shop/src/main.rs")));
        assert!(!folder.covers(Path::new("/code/app-two")));
        assert!(!folder.covers(Path::new("/code")));
    }
}
