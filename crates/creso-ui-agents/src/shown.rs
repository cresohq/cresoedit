//! The chats whose transcripts a window needs.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// How many chats keep their transcripts in the editor: the one the window shows and the ones it
/// showed before it. Going back to one of them shows it at once, and nothing is sent or parsed
/// again.
const KEPT: usize = 4;

/// The chats a window showed last, the newest first. All are of one project.
#[derive(Debug, Default)]
pub(crate) struct Shown {
    project: PathBuf,
    chats: VecDeque<String>,
}

impl Shown {
    /// The project and the chat the window shows, or showed last.
    pub(crate) fn newest(&self) -> Option<(&Path, &str)> {
        Some((&self.project, self.chats.front()?))
    }

    pub(crate) fn project(&self) -> Option<PathBuf> {
        (!self.chats.is_empty()).then(|| self.project.clone())
    }

    /// The chats, if they are of `project`.
    pub(crate) fn of(&self, project: &Path) -> impl Iterator<Item = &str> {
        let chats = (self.project == project).then_some(&self.chats);
        chats.into_iter().flatten().map(String::as_str)
    }

    /// The window shows `chat` now. Returns the project it left for that.
    pub(crate) fn show(&mut self, project: &Path, chat: &str) -> Option<PathBuf> {
        let left = self.project().filter(|before| before != project);
        if self.project != project {
            self.chats.clear();
            self.project = project.to_path_buf();
        }
        self.chats.retain(|shown| shown != chat);
        self.chats.push_front(chat.to_owned());
        self.chats.truncate(KEPT);
        left
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chats(shown: &Shown, project: &str) -> Vec<String> {
        shown.of(Path::new(project)).map(str::to_owned).collect()
    }

    #[test]
    fn the_last_chats_of_one_project_are_kept() {
        let mut shown = Shown::default();
        let one = Path::new("/one");
        for chat in ["a", "b", "c", "d", "a", "e"] {
            assert_eq!(shown.show(one, chat), None, "{chat}");
        }
        assert_eq!(shown.newest(), Some((one, "e")));
        assert_eq!(chats(&shown, "/one"), ["e", "a", "d", "c"]);
        assert_eq!(chats(&shown, "/two"), [""; 0]);

        // The window opened another project: the chats of the first one are not needed any more.
        assert_eq!(shown.show(Path::new("/two"), "f"), Some(one.to_path_buf()));
        assert_eq!(chats(&shown, "/two"), ["f"]);
        assert_eq!(chats(&shown, "/one"), [""; 0]);
    }
}
