//! Which Pilot runner a window's views (sidebar indicator, Pilot stage) follow after the window
//! switched projects: only the runner of the window's current project, never another's.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// What a view does with the runner it follows once the window shows `project`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Follow<R> {
    /// Nothing to do: it already follows the project's runner, or neither exists.
    Keep,
    /// Switch to the project's runner.
    Show(R),
    /// Drop the runner it follows: the project has none (its Pilot was never opened).
    Clear,
}

/// Decides the runner for `project` from the existing `runners` (keyed by project path) and the
/// runner the view follows now. Never picks a runner of another project and never asks for one
/// to be created.
pub(crate) fn follow_runner<R: PartialEq + Clone>(
    runners: &HashMap<PathBuf, R>,
    project: &Path,
    current: Option<&R>,
) -> Follow<R> {
    match (runners.get(project), current) {
        (Some(target), Some(current)) if target == current => Follow::Keep,
        (Some(target), _) => Follow::Show(target.clone()),
        (None, Some(_)) => Follow::Clear,
        (None, None) => Follow::Keep,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runners() -> HashMap<PathBuf, u32> {
        HashMap::from([(PathBuf::from("/a"), 1), (PathBuf::from("/b"), 2)])
    }

    #[test]
    fn keeps_the_current_projects_runner() {
        assert_eq!(
            follow_runner(&runners(), Path::new("/a"), Some(&1)),
            Follow::Keep
        );
    }

    #[test]
    fn switches_to_the_new_projects_runner() {
        assert_eq!(
            follow_runner(&runners(), Path::new("/b"), Some(&1)),
            Follow::Show(2)
        );
    }

    #[test]
    fn shows_an_existing_runner_when_nothing_was_followed() {
        assert_eq!(
            follow_runner(&runners(), Path::new("/a"), None),
            Follow::Show(1)
        );
    }

    #[test]
    fn clears_when_the_new_project_has_no_runner() {
        assert_eq!(
            follow_runner(&runners(), Path::new("/c"), Some(&1)),
            Follow::Clear
        );
    }

    #[test]
    fn stays_free_for_a_project_without_runner() {
        assert_eq!(
            follow_runner(&runners(), Path::new("/c"), None),
            Follow::Keep
        );
        assert_eq!(
            follow_runner(&HashMap::new(), Path::new("/a"), None::<&u32>),
            Follow::Keep
        );
    }

    #[test]
    fn never_follows_another_projects_runner() {
        let only_a = HashMap::from([(PathBuf::from("/a"), 1)]);
        assert_eq!(
            follow_runner(&only_a, Path::new("/b"), Some(&1)),
            Follow::Clear
        );
        assert_eq!(follow_runner(&only_a, Path::new("/b"), None), Follow::Keep);
    }
}
