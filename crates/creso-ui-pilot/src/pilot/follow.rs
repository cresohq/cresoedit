//! Which Pilot runner a window's views (sidebar indicator, Pilot stage) follow after the window
//! switched projects: only the runner of the window's current project, never another's.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// What a view does with the runner it follows once the window shows `project`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Follow<R> {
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

    #[test]
    fn follows_only_the_runner_of_the_shown_project() {
        let both: &[(&str, u32)] = &[("/a", 1), ("/b", 2)];
        let only_a: &[(&str, u32)] = &[("/a", 1)];
        // (case, runners, shown project, followed runner, decision)
        let cases = [
            (
                "keeps the project's runner",
                both,
                "/a",
                Some(1),
                Follow::Keep,
            ),
            (
                "switches to the new project's",
                both,
                "/b",
                Some(1),
                Follow::Show(2),
            ),
            (
                "shows it when none was followed",
                both,
                "/a",
                None,
                Follow::Show(1),
            ),
            (
                "clears when the project has none",
                both,
                "/c",
                Some(1),
                Follow::Clear,
            ),
            (
                "stays free without a runner",
                both,
                "/c",
                None,
                Follow::Keep,
            ),
            (
                "stays free without any runner",
                &[],
                "/a",
                None,
                Follow::Keep,
            ),
            (
                "never keeps another project's",
                only_a,
                "/b",
                Some(1),
                Follow::Clear,
            ),
            (
                "never shows another project's",
                only_a,
                "/b",
                None,
                Follow::Keep,
            ),
        ];
        for (case, runners, project, current, decision) in cases {
            let runners: HashMap<PathBuf, u32> = runners
                .iter()
                .map(|(path, runner)| (PathBuf::from(path), *runner))
                .collect();
            assert_eq!(
                follow_runner(&runners, Path::new(project), current.as_ref()),
                decision,
                "{case}"
            );
        }
    }
}
