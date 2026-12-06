//! Decides which window opens the folders and files of a launch.

use std::path::{Path, PathBuf};

/// The existing paths of a launch, sorted by what they are.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct LaunchTargets {
    /// Folders, with links resolved like the project roots of open windows.
    pub(super) dirs: Vec<PathBuf>,
    pub(super) files: Vec<PathBuf>,
}

/// One thing to do for a launch. A window is named by its position in the list given to [`plan`].
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// Open the files as tabs of an open window.
    OpenFiles { window: usize, files: Vec<PathBuf> },
    /// Open the folder as the project of an open window that has none. With `files`, these become
    /// its tabs; without, the project's own tabs come back.
    OpenProject {
        window: usize,
        dir: PathBuf,
        files: Vec<PathBuf>,
    },
    /// Open a new window with the project (if any) and the files.
    NewWindow {
        project: Option<PathBuf>,
        files: Vec<PathBuf>,
    },
    /// Bring an open window to the front.
    Focus(usize),
}

/// A window that takes part in a launch: an open one, or one to be opened.
struct Destination {
    window: Option<usize>,
    root: Option<PathBuf>,
    opens_project: bool,
    files: Vec<PathBuf>,
}

impl Destination {
    const fn new(window: Option<usize>, root: Option<PathBuf>, opens_project: bool) -> Self {
        Self {
            window,
            root,
            opens_project,
            files: Vec::new(),
        }
    }

    fn into_step(self) -> Option<Step> {
        match (self.window, self.root) {
            (Some(window), Some(dir)) if self.opens_project => Some(Step::OpenProject {
                window,
                dir,
                files: self.files,
            }),
            // An open window that already shows the folder is only brought to the front.
            (Some(_), _) if self.files.is_empty() => None,
            (Some(window), _) => Some(Step::OpenFiles {
                window,
                files: self.files,
            }),
            (None, project) => Some(Step::NewWindow {
                project,
                files: self.files,
            }),
        }
    }
}

/// Plans a launch.
///
/// `windows` holds the project root of every open window (`None` without a project) and `active`
/// the position of the window in front.
///
/// - A folder that is open in a window brings that window to the front. Otherwise it opens in a
///   window without a project, or in a new window.
/// - A file opens in the window whose project contains it (the innermost one), otherwise in the
///   active window.
/// - A launch without paths brings the active window to the front.
pub(super) fn plan(
    targets: &LaunchTargets,
    windows: &[Option<PathBuf>],
    active: Option<usize>,
) -> Vec<Step> {
    let mut destinations: Vec<Destination> = windows
        .iter()
        .enumerate()
        .map(|(window, root)| Destination::new(Some(window), root.clone(), false))
        .collect();
    let mut last = None;
    for dir in &targets.dirs {
        last = Some(place_dir(&mut destinations, dir));
    }
    for file in &targets.files {
        let position = place_file(&mut destinations, file, active);
        if let Some(destination) = destinations.get_mut(position) {
            destination.files.push(file.clone());
        }
        last = Some(position);
    }

    // The window touched last comes to the front; a new window is in front by itself.
    let front = last
        .and_then(|position| destinations.get(position))
        .map_or_else(
            || {
                active
                    .filter(|window| *window < windows.len())
                    .or_else(|| (!windows.is_empty()).then_some(0))
            },
            |destination| destination.window,
        );
    let mut steps: Vec<Step> = destinations
        .into_iter()
        .filter_map(Destination::into_step)
        .collect();
    match front {
        Some(window) => steps.push(Step::Focus(window)),
        // Nothing is open and nothing was asked for: a launch still shows a window.
        None if steps.is_empty() => steps.push(Step::NewWindow {
            project: None,
            files: Vec::new(),
        }),
        None => {}
    }
    steps
}

/// The destination for a folder: the window that shows it, a window without a project, or a new
/// window.
fn place_dir(destinations: &mut Vec<Destination>, dir: &Path) -> usize {
    if let Some(open) = destinations
        .iter()
        .position(|destination| destination.root.as_deref() == Some(dir))
    {
        return open;
    }
    if let Some((free, destination)) = destinations
        .iter_mut()
        .enumerate()
        .find(|(_, destination)| destination.root.is_none())
    {
        destination.root = Some(dir.to_path_buf());
        destination.opens_project = true;
        return free;
    }
    destinations.push(Destination::new(None, Some(dir.to_path_buf()), true));
    destinations.len() - 1
}

/// The destination for a file: the project that contains it, the active window, the first
/// window, or a new window without a project.
fn place_file(destinations: &mut Vec<Destination>, file: &Path, active: Option<usize>) -> usize {
    containing(destinations, file)
        .or_else(|| {
            destinations
                .iter()
                .position(|destination| active.is_some() && destination.window == active)
        })
        .or_else(|| (!destinations.is_empty()).then_some(0))
        .unwrap_or_else(|| {
            destinations.push(Destination::new(None, None, false));
            destinations.len() - 1
        })
}

/// The destination whose project contains `file`; the innermost one when projects are nested.
fn containing(destinations: &[Destination], file: &Path) -> Option<usize> {
    destinations
        .iter()
        .enumerate()
        .filter_map(|(position, destination)| {
            let root = destination.root.as_deref()?;
            file.starts_with(root)
                .then(|| (position, root.components().count()))
        })
        .max_by_key(|(_, depth)| *depth)
        .map(|(position, _)| position)
}

#[cfg(test)]
mod tests;
