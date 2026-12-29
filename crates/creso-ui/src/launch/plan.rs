//! Decides which window opens the folders and files of a launch.

use std::path::{Path, PathBuf};

/// The paths of a launch, sorted by what they are.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct LaunchTargets {
    /// Folders, with links resolved like the project roots of open windows.
    pub(super) dirs: Vec<PathBuf>,
    /// Files, with the links of their folder resolved.
    pub(super) files: Vec<PathBuf>,
    /// The files that do not exist yet; also in `files`. They open as empty tabs.
    pub(super) new_files: Vec<PathBuf>,
    /// Paths that cannot be read, or do not exist and cannot be created. They open nothing.
    pub(super) unreadable: Vec<PathBuf>,
}

/// What the window says about the paths of a launch that could not be opened.
pub(super) fn unreadable_notice(paths: &[PathBuf]) -> Option<String> {
    let (first, rest) = paths.split_first()?;
    let first = first.display();
    Some(if rest.is_empty() {
        tr!("app.plan.cannot_open_it_does_not_exist", first)
    } else {
        tr!(
            "app.plan.cannot_open_and_more_they_do",
            first,
            count = rest.len()
        )
    })
}

/// What startup opens once the windows of the saved session are open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FirstWindow {
    /// The saved session brought windows back; a launch with paths uses them.
    Restored,
    /// Startup opens a window itself (the last active project, or an empty one): nothing came
    /// back and the launch names no paths, or unsaved tabs without a project wait for a window.
    Fallback,
    /// Nothing came back and the launch names paths: the launch opens the only window. An empty
    /// window opened before it would not count as free while it still looks for unsaved tabs, and
    /// the launch would often open a second window next to it.
    FromLaunch,
}

/// Decides [`FirstWindow`] from the number of `restored` windows, whether the launch of this
/// process names paths, and whether backups of unsaved tabs without a project wait for a window
/// (`unsaved_without_project`; only asked when nothing came back and the launch names paths).
pub(crate) const fn first_window(
    restored: usize,
    launch_has_paths: bool,
    unsaved_without_project: bool,
) -> FirstWindow {
    if restored > 0 {
        FirstWindow::Restored
    } else if launch_has_paths && !unsaved_without_project {
        FirstWindow::FromLaunch
    } else {
        FirstWindow::Fallback
    }
}

/// What a launch needs to know about an open window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OpenWindow {
    /// Its project folder, `None` without a project.
    pub(super) root: Option<PathBuf>,
    /// Whether it has tabs. Opening a project replaces them, so a window without a project
    /// only takes a folder while it is empty: its tabs may hold edits that are not saved.
    pub(super) has_tabs: bool,
    /// Whether files can open in it. A window with a project of another computer has no editor.
    pub(super) takes_files: bool,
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

/// Tracks which window ends up in front as a launch plan executes.
///
/// Pre-launch windows are addressed by their position in the list given to [`plan`]. Each
/// [`Step::NewWindow`] that succeeds becomes the front window, and a later [`Step::Focus`] brings
/// an existing window back to the front.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FrontWindow<H> {
    handle: Option<H>,
}

impl<H> FrontWindow<H> {
    /// Starts from the pre-launch active window, if one is open.
    pub(super) fn from_open<T>(
        open: &[T],
        active: Option<usize>,
        handle_of: impl FnOnce(&T) -> H,
    ) -> Self {
        Self {
            handle: active.and_then(|index| open.get(index)).map(handle_of),
        }
    }

    /// Records the handle of a newly opened window as the current front window.
    pub(super) fn opened(&mut self, handle: H) {
        self.handle = Some(handle);
    }

    /// Records an existing window that was brought to the front.
    pub(super) fn focused(&mut self, handle: H) {
        self.handle = Some(handle);
    }
}

impl<H: Eq> FrontWindow<H> {
    /// Resolves the window that should display a launch notice from the live tracked windows.
    ///
    /// Returns the tracked front window when it is still open, or falls back to the first
    /// remaining window so a launch error is not dropped if the preferred window closed.
    pub(super) fn resolve<T>(self, tracked: &[T], handle_of: impl Fn(&T) -> H) -> Option<&T> {
        self.handle
            .and_then(|front| tracked.iter().find(|entry| handle_of(entry) == front))
            .or_else(|| tracked.first())
    }
}

/// A window that takes part in a launch: an open one, or one to be opened.
struct Destination {
    window: Option<usize>,
    root: Option<PathBuf>,
    /// An open window without a project and without tabs: a folder may open in it.
    free: bool,
    takes_files: bool,
    opens_project: bool,
    files: Vec<PathBuf>,
}

impl Destination {
    /// An open window, as it is before the launch.
    fn open(window: usize, state: &OpenWindow) -> Self {
        Self {
            window: Some(window),
            root: state.root.clone(),
            free: state.root.is_none() && !state.has_tabs,
            takes_files: state.takes_files,
            opens_project: false,
            files: Vec::new(),
        }
    }

    /// A window the launch opens, with `project` or without one.
    const fn new_window(project: Option<PathBuf>) -> Self {
        Self {
            window: None,
            root: project,
            free: false,
            takes_files: true,
            opens_project: false,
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
/// `windows` holds every open window and `active` the position of the window in front.
///
/// - A folder that is open in a window brings that window to the front. Otherwise it opens in a
///   window that has neither a project nor tabs, or in a new window.
/// - A file opens in the window whose project contains it (the innermost one), otherwise in the
///   active window.
/// - A launch without paths brings the active window to the front.
pub(super) fn plan(
    targets: &LaunchTargets,
    windows: &[OpenWindow],
    active: Option<usize>,
) -> Vec<Step> {
    let mut destinations: Vec<Destination> = windows
        .iter()
        .enumerate()
        .map(|(window, state)| Destination::open(window, state))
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

/// The destination for a folder: the window that shows it, an empty window without a project, or
/// a new window.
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
        .find(|(_, destination)| destination.free)
    {
        destination.root = Some(dir.to_path_buf());
        destination.free = false;
        destination.opens_project = true;
        return free;
    }
    destinations.push(Destination::new_window(Some(dir.to_path_buf())));
    destinations.len() - 1
}

/// The destination for a file: the project that contains it, the active window, the first
/// window that takes files, or a new window without a project.
fn place_file(destinations: &mut Vec<Destination>, file: &Path, active: Option<usize>) -> usize {
    containing(destinations, file)
        .or_else(|| {
            let mut open = destinations.iter();
            open.position(|open| active.is_some() && open.window == active && open.takes_files)
        })
        .or_else(|| destinations.iter().position(|open| open.takes_files))
        .unwrap_or_else(|| {
            destinations.push(Destination::new_window(None));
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
