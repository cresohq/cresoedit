//! Opens the files and folders a launch asks for.
//!
//! On Linux and Windows, `cresoedit <files and folders>`, the desktop entry
//! (`Exec=cresoedit %F`) and the Explorer start a process per call. The first one becomes the app. Every later one hands its paths to the first
//! and exits, so a file opened from the file manager shows up in the running window.
//!
//! macOS starts the app once by itself and hands it URLs: `file://` URLs from Finder, the Dock,
//! and `open`, and the URL of the `cresoedit` command (see `creso_core::launch::shell_command`).
//! Both go through the same plan.

pub(crate) mod chat;
pub(crate) mod new_files;
mod plan;

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use async_channel::{Receiver, Sender};
use creso_core::launch::instance::{Claim, InstanceListener, claim};
use creso_core::{
    FileKind, LaunchActivation, LaunchRequest, WindowSession, canonicalize_project_path,
};
use creso_kit::{AnyWindowHandle, App, AsyncApp, Entity};
use tracing::{debug, error, warn};

pub(crate) use self::plan::{FirstWindow, first_window};
use self::plan::{FrontWindow, LaunchTargets, OpenWindow, Step};
use crate::app_state::{self, AfterLaunch, AppState};
use crate::workspace::CresoWorkspace;

/// The launch of this process: its own request, and the ways later launches arrive.
pub(crate) struct Launch {
    request: LaunchRequest,
    listener: Option<InstanceListener>,
    /// Requests that arrive later: from the socket (Linux), the pipe (Windows), or from the
    /// system (macOS).
    later: (Sender<LaunchRequest>, Receiver<LaunchRequest>),
}

impl Default for Launch {
    fn default() -> Self {
        Self::new(LaunchRequest::default(), None)
    }
}

/// Reads the command line and makes this process the running instance. `None` when another
/// instance took the request over: this process should exit.
pub(crate) fn claim_instance() -> Option<Launch> {
    if !cfg!(any(target_os = "linux", windows)) {
        return Some(Launch::default());
    }
    let cwd =
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from(std::path::MAIN_SEPARATOR_STR));
    let mut request = LaunchRequest::from_args(std::env::args_os().skip(1), &cwd);
    // The launcher's tokens let the running instance bring its window to the front.
    request.activation = LaunchActivation::from_env(|name| std::env::var_os(name));
    let claimed = claim(&creso_core::runtime_dir(), &request);
    // This process opens its own windows: the platform uses the tokens on its own when it starts.
    request.activation = LaunchActivation::default();
    match claimed {
        Ok(Claim::Forwarded) => None,
        Ok(Claim::Primary(listener)) => Some(Launch::new(request, Some(listener))),
        Err(err) => {
            // Still start: the user asked for an editor. Later launches open their own app.
            warn!(%err, "Starting without the single-instance socket or pipe");
            Some(Launch::new(request, None))
        }
    }
}

impl Launch {
    fn new(request: LaunchRequest, listener: Option<InstanceListener>) -> Self {
        let later = async_channel::unbounded();
        // Windows serves the pipe at once and queues launches until `start`: a launch waits only
        // a few seconds for its answer, and a cold start with a restored session takes longer.
        #[cfg(windows)]
        let listener = listener.and_then(|listener| {
            serve_now(listener, later.0.clone());
            None
        });
        Self {
            request,
            listener,
            later,
        }
    }

    /// Whether the command line of this process names files, folders, or a chat.
    pub(crate) const fn has_paths(&self) -> bool {
        asks_for_window(&self.request)
    }

    /// Opens the chats of notifications the user clicks.
    #[cfg(target_os = "macos")]
    pub(crate) fn open_chat_handler(&self) -> impl Fn(creso_core::launch::ChatLink) + 'static {
        let sender = self.later.0.clone();
        move |chat| {
            let request = LaunchRequest {
                chat: Some(chat),
                ..LaunchRequest::default()
            };
            let _ = sender.try_send(request);
        }
    }

    /// The handler for the URLs macOS asks the app to open. Requests that arrive before
    /// [`Self::start`] (the URLs a launch from Finder starts the app with) wait for it.
    pub(crate) fn open_urls_handler(&self) -> impl FnMut(Vec<String>) + 'static {
        let sender = self.later.0.clone();
        move |urls| {
            let request = LaunchRequest::from_urls(&urls);
            debug!(paths = request.paths.len(), "The system asked to open URLs");
            let _ = sender.try_send(request);
        }
    }

    /// Opens the paths of this launch and of every later one. Call it once the saved windows are
    /// open. Nothing runs between launches: the listener thread sleeps in `accept`, and the task
    /// below waits on the channel. Requests run sequentially so pending external activation tokens
    /// and newly opened windows cannot race across concurrent launches.
    ///
    /// `after_launch` runs once the paths of this process are open.
    pub(crate) fn start(self, after_launch: AfterLaunch, cx: &App) {
        let Self {
            request,
            listener,
            later: (sender, requests),
        } = self;
        if let Some(listener) = listener
            && let Err(err) = listener.serve(move |request| {
                let _ = sender.send_blocking(request);
            })
        {
            warn!(?err, "Cannot listen for later launches");
        }
        // Ends at once when nothing holds a sender: no socket or pipe and no URL handler.
        cx.spawn(async move |cx| {
            if asks_for_window(&request) {
                open_request(request, cx).await;
                // A start without saved windows leaves its window to this launch (see
                // `FirstWindow::FromLaunch`). Like startup, quit when no window could open.
                if cx.update(|cx| tracked_windows(cx).is_empty()) {
                    error!("Failed to open any CresoEdit window for the launch");
                    cx.update(|cx| cx.quit());
                    return;
                }
            }
            cx.update(|cx| after_launch.run(cx));
            while let Ok(request) = requests.recv().await {
                open_request(request, cx).await;
            }
        })
        .detach();
    }
}

/// Whether `request` opens more than an empty window.
const fn asks_for_window(request: &LaunchRequest) -> bool {
    !request.paths.is_empty() || request.chat.is_some()
}

/// Hands every later launch to `sender`, from now on.
#[cfg(windows)]
fn serve_now(listener: InstanceListener, sender: Sender<LaunchRequest>) {
    if let Err(err) = listener.serve(move |request| {
        let _ = sender.send_blocking(request);
    }) {
        warn!(?err, "Cannot listen for later launches");
    }
}

/// Clears any pending platform activation token when a launch request finishes or is cancelled.
struct PendingActivationGuard;

impl Drop for PendingActivationGuard {
    fn drop(&mut self) {
        set_pending_activation(LaunchActivation::default());
    }
}

#[expect(
    clippy::future_not_send,
    reason = "runs on GPUI's single-threaded foreground executor via cx.spawn"
)]
async fn open_request(request: LaunchRequest, cx: &AsyncApp) {
    let LaunchRequest {
        paths,
        chat,
        activation,
    } = request;
    let project = chat.as_ref().map(|chat| chat.project.clone());
    let targets = cx
        .background_executor()
        .spawn(async move {
            let mut targets = read_targets(paths);
            // It is known already, and may be on another computer.
            let project = project.filter(|project| !targets.dirs.contains(project));
            targets.dirs.extend(project);
            targets
        })
        .await;
    // The window that comes to the front, or opens, uses the launch's tokens. A token
    // is used once: when a launch opens a new window and also adds files to an open one,
    // the new window takes it. Keep the token pending until any async new window opens.
    set_pending_activation(activation);
    let _clear_activation = PendingActivationGuard;
    open_targets(&targets, cx).await;
    if let Some(chat) = chat {
        // Later launches do not wait for its project to load.
        cx.update(|cx| chat::show_soon(chat, cx));
    }
}

/// Hands the activation tokens of a launch to the platform for the next window activation.
#[cfg(target_os = "linux")]
fn set_pending_activation(activation: LaunchActivation) {
    use creso_kit_linux::external_activation::{ExternalActivation, set_pending};
    set_pending((!activation.is_empty()).then_some(ExternalActivation {
        xdg_activation_token: activation.xdg_activation_token,
        desktop_startup_id: activation.desktop_startup_id,
    }));
}

/// Only Linux launches carry activation tokens.
#[cfg(not(target_os = "linux"))]
fn set_pending_activation(_activation: LaunchActivation) {}

/// Sorts the paths into folders, files, and paths that cannot be read. A missing text file in an
/// existing folder is a new file.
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
            Ok(_) => {
                let file = in_resolved_folder(&path);
                if !targets.files.contains(&file) {
                    targets.files.push(file);
                }
            }
            Err(err) if err.kind() == ErrorKind::NotFound && can_create(&path) => {
                let file = in_resolved_folder(&path);
                if !targets.files.contains(&file) {
                    targets.new_files.push(file.clone());
                    targets.files.push(file);
                }
            }
            Err(err) => {
                warn!(path = %path.display(), %err, "Cannot open a launch path");
                targets.unreadable.push(path);
            }
        }
    }
    targets
}

/// Whether a missing `path` can open as a new file: a text file in an existing folder. An image
/// or PDF cannot start out empty.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn can_create(path: &Path) -> bool {
    FileKind::from_path(path) == FileKind::Text && path.parent().is_some_and(Path::is_dir)
}

/// `file` with the links of its folder resolved, like the project roots of open windows. A file
/// given through a linked folder is then found in the project that contains it, and opens under
/// the same path as from the Explorer. The file's own name stays as given.
fn in_resolved_folder(file: &Path) -> PathBuf {
    match (file.parent(), file.file_name()) {
        (Some(folder), Some(name)) => canonicalize_project_path(folder).join(name),
        _ => file.to_path_buf(),
    }
}

#[expect(
    clippy::future_not_send,
    reason = "runs on GPUI's single-threaded foreground executor via cx.spawn"
)]
async fn open_targets(targets: &LaunchTargets, cx: &AsyncApp) {
    let (windows, steps, mut front) = cx.update(|cx| {
        new_files::remember(&targets.new_files, cx);
        let windows = tracked_windows(cx);
        let open: Vec<OpenWindow> = windows
            .iter()
            .map(|(_, workspace)| {
                let workspace = workspace.read(cx);
                OpenWindow {
                    root: workspace.launch_project_root(),
                    has_tabs: workspace.has_open_tabs(),
                    takes_files: !workspace.is_away(),
                }
            })
            .collect();
        // macOS hands paths over before it brings the app to the front: no window is active yet, so
        // the front window of the app's window order stands in.
        let position = |handle: AnyWindowHandle| {
            windows
                .iter()
                .position(|(open, _)| open.window_id() == handle.window_id())
        };
        let active = cx
            .active_window()
            .and_then(position)
            .or_else(|| cx.window_stack()?.into_iter().find_map(position));
        let steps = plan::plan(targets, &open, active);
        let front = FrontWindow::from_open(&windows, active, |(handle, _)| handle.window_id());
        (windows, steps, front)
    });

    for step in steps {
        match step {
            Step::OpenFiles { window, files } => {
                cx.update(|cx| {
                    update_workspace(windows.get(window), cx, |workspace, window, cx| {
                        workspace.open_launch_files(files, window, cx);
                    });
                });
            }
            Step::OpenProject { window, dir, files } => {
                cx.update(|cx| {
                    update_workspace(windows.get(window), cx, |workspace, window, cx| {
                        workspace.open_launch_project(&dir, files, window, cx);
                    });
                });
            }
            Step::NewWindow { project, files } => {
                let session = WindowSession {
                    project_path: project,
                    active_file: files.last().cloned(),
                    open_files: files,
                    ..WindowSession::default()
                };
                let task = cx.update(|cx| app_state::open_editor_window(Some(session), true, cx));
                match task.await {
                    Ok(handle) => front.opened(handle.window_id()),
                    Err(err) => warn!(?err, "Cannot open a window for a launch"),
                }
            }
            Step::Focus(window) => {
                cx.update(|cx| {
                    if let Some((handle, _)) = windows.get(window)
                        && handle
                            .update(cx, |_, window, _| window.activate_window())
                            .is_ok()
                    {
                        front.focused(handle.window_id());
                    }
                });
            }
        }
    }
    cx.update(|cx| {
        // A path that does not exist opens nothing. Say so in the window that came to the front.
        if let Some(notice) = plan::unreadable_notice(&targets.unreadable) {
            let tracked = tracked_windows(cx);
            let target = front.resolve(&tracked, |(handle, _)| handle.window_id());
            update_workspace(target, cx, |workspace, _, cx| {
                workspace.set_error(notice);
                cx.notify();
            });
        }
        cx.activate(true);
    });
}

/// Returns all currently open tracked windows whose workspace entity is still alive.
fn tracked_windows(cx: &App) -> Vec<(AnyWindowHandle, Entity<CresoWorkspace>)> {
    cx.try_global::<AppState>().map_or_else(Vec::new, |state| {
        state
            .windows
            .iter()
            .filter_map(|tracked| Some((tracked.handle, tracked.workspace.upgrade()?)))
            .collect()
    })
}

fn update_workspace(
    target: Option<&(AnyWindowHandle, Entity<CresoWorkspace>)>,
    cx: &mut App,
    update: impl FnOnce(
        &mut CresoWorkspace,
        &mut creso_kit::Window,
        &mut creso_kit::Context<'_, CresoWorkspace>,
    ),
) {
    let Some((handle, workspace)) = target else {
        return;
    };
    let _ = handle.update(cx, |_, window, cx| {
        workspace.update(cx, |workspace, cx| update(workspace, window, cx));
    });
}

#[cfg(test)]
mod tests;
