//! Opens what a `cresoedit` command line asks for (Linux).
//!
//! `cresoedit <files and folders>` and the desktop entry (`Exec=cresoedit %F`) start a process per
//! call. The first one becomes the app. Every later one hands its paths to the first and exits,
//! so a file opened from the file manager shows up in the running window. macOS starts the app
//! once by itself; nothing here runs there.

mod plan;

use std::path::PathBuf;

use creso_core::launch::instance::{Claim, InstanceListener, claim};
use creso_core::{LaunchRequest, WindowSession, canonicalize_project_path};
use gpui_kit::{AnyWindowHandle, App, Entity};
use tracing::warn;

use self::plan::{LaunchTargets, Step};
use crate::app_state::{self, AppState};
use crate::workspace::CresoWorkspace;

/// The launch of this process: its own request, and the socket for later launches.
#[derive(Default)]
pub(crate) struct Launch {
    request: LaunchRequest,
    listener: Option<InstanceListener>,
}

/// Reads the command line and makes this process the running instance. `None` when another
/// instance took the request over: this process should exit.
pub(crate) fn claim_instance() -> Option<Launch> {
    if !cfg!(target_os = "linux") {
        return Some(Launch::default());
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let request = LaunchRequest::from_args(std::env::args_os().skip(1), &cwd);
    match claim(&creso_core::runtime_dir(), &request) {
        Ok(Claim::Forwarded) => None,
        Ok(Claim::Primary(listener)) => Some(Launch {
            request,
            listener: Some(listener),
        }),
        Err(err) => {
            // Still start: the user asked for an editor. Later launches open their own app.
            warn!(%err, "Starting without the single-instance socket");
            Some(Launch {
                request,
                listener: None,
            })
        }
    }
}

impl Launch {
    /// Opens the paths of this launch and of every later one. Call it once the saved windows are
    /// open. Nothing runs between launches: the listener thread sleeps in `accept`.
    pub(crate) fn start(self, cx: &App) {
        let Self { request, listener } = self;
        if !request.paths.is_empty() {
            open_request(request, cx);
        }
        let Some(listener) = listener else {
            return;
        };
        let (sender, requests) = async_channel::unbounded();
        if let Err(err) = listener.serve(move |request| {
            let _ = sender.send_blocking(request);
        }) {
            warn!(?err, "Cannot listen for later launches");
            return;
        }
        cx.spawn(async move |cx| {
            while let Ok(request) = requests.recv().await {
                cx.update(|cx| open_request(request, cx));
            }
        })
        .detach();
    }
}

fn open_request(request: LaunchRequest, cx: &App) {
    cx.spawn(async move |cx| {
        let targets = cx
            .background_executor()
            .spawn(async move { read_targets(request.paths) })
            .await;
        cx.update(|cx| open_targets(&targets, cx));
    })
    .detach();
}

/// Sorts the paths into folders and files. Paths that cannot be read are left out.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn read_targets(paths: Vec<PathBuf>) -> LaunchTargets {
    let mut targets = LaunchTargets::default();
    for path in paths {
        match std::fs::metadata(&path) {
            Ok(metadata) if metadata.is_dir() => {
                let dir = canonicalize_project_path(&path);
                if !targets.dirs.contains(&dir) {
                    targets.dirs.push(dir);
                }
            }
            Ok(_) => targets.files.push(path),
            Err(err) => warn!(path = %path.display(), %err, "Cannot open a launch path"),
        }
    }
    targets
}

fn open_targets(targets: &LaunchTargets, cx: &mut App) {
    let windows: Vec<(AnyWindowHandle, Entity<CresoWorkspace>)> = cx
        .global::<AppState>()
        .windows
        .iter()
        .filter_map(|tracked| Some((tracked.handle, tracked.workspace.upgrade()?)))
        .collect();
    let roots: Vec<Option<PathBuf>> = windows
        .iter()
        .map(|(_, workspace)| workspace.read(cx).launch_project_root())
        .collect();
    let active = cx.active_window().and_then(|active| {
        windows
            .iter()
            .position(|(handle, _)| handle.window_id() == active.window_id())
    });

    for step in plan::plan(targets, &roots, active) {
        match step {
            Step::OpenFiles { window, files } => {
                update_workspace(windows.get(window), cx, |workspace, window, cx| {
                    workspace.open_paths_async(files, window, cx);
                });
            }
            Step::OpenProject { window, dir, files } => {
                update_workspace(windows.get(window), cx, |workspace, window, cx| {
                    workspace.open_launch_project(&dir, files, window, cx);
                });
            }
            Step::NewWindow { project, files } => {
                let session = WindowSession {
                    project_path: project,
                    active_file: files.last().cloned(),
                    open_files: files,
                    geometry: None,
                };
                if let Err(err) = app_state::open_editor_window(Some(session), true, cx) {
                    warn!(?err, "Cannot open a window for a launch");
                }
            }
            Step::Focus(window) => {
                if let Some((handle, _)) = windows.get(window) {
                    let _ = handle.update(cx, |_, window, _| window.activate_window());
                }
            }
        }
    }
    cx.activate(true);
}

fn update_workspace(
    target: Option<&(AnyWindowHandle, Entity<CresoWorkspace>)>,
    cx: &mut App,
    update: impl FnOnce(
        &mut CresoWorkspace,
        &mut gpui_kit::Window,
        &mut gpui_kit::Context<'_, CresoWorkspace>,
    ),
) {
    let Some((handle, workspace)) = target else {
        return;
    };
    let _ = handle.update(cx, |_, window, cx| {
        workspace.update(cx, |workspace, cx| update(workspace, window, cx));
    });
}
