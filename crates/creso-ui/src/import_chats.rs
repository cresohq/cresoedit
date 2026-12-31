//! UI flows for importing chats from Claude Code, Codex, and Antigravity:
//! automatic background import when adding a new local project, batch import after first-run
//! setup, the Projects sidebar import dialog, and the corner notice toast with Show & Undo.

mod dialog;
mod toast;

use std::path::{Path, PathBuf};

use creso_chats_client::protocol::{Answer, Command, ImportChatsReport, ImportCommand};
use creso_kit::{Context, Window};
use creso_ui_agents::chats;

pub(crate) use dialog::{ImportChatsModal, open_import_chats_dialog, render_import_chats_card};
pub(crate) use toast::{ImportToastState, render_import_toast};

use crate::workspace::CresoWorkspace;

/// Compares two project paths using already canonicalized local paths (case-insensitive on Windows).
pub(crate) fn same_project_path(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    } else {
        a == b
    }
}

/// Triggers automatic background chat import when a newly added local project is opened,
/// respecting the "Import chats when adding a project" setting.
pub(crate) fn maybe_auto_import_new_project(
    ws: &CresoWorkspace,
    project: PathBuf,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    if !ws.config.import_chats_on_add
        || creso_ssh::is_remote(&project)
        || creso_chats_client::away::is_away(&project)
    {
        return;
    }
    import_projects(vec![project], window, cx);
}

/// Triggers background chat imports for local projects added manually or through setup.
///
/// Setup imports run regardless of `import_chats_on_add` (which controls automatic import only)
/// and run sequentially so multi-project reports merge into a single corner notice without racing.
pub(crate) fn import_projects(
    projects: Vec<PathBuf>,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let local: Vec<PathBuf> = projects
        .into_iter()
        .filter(|path| !creso_ssh::is_remote(path) && !creso_chats_client::away::is_away(path))
        .collect();
    if local.is_empty() {
        return;
    }
    let (finished, run) = ImportRun::new();
    cx.spawn_in(window, async move |this, cx| {
        let _finished = finished;
        for project in local {
            if run.cancelled.get() {
                break;
            }
            let Ok(rx) = cx.update(|_, cx| {
                chats::answer(
                    Command::Import(ImportCommand::ImportChats {
                        project,
                        selection: None,
                    }),
                    cx,
                )
            }) else {
                return;
            };
            let response = rx.recv().await;
            let Ok(Ok(Answer::ImportedChats(report))) = response else {
                tracing::warn!(?response, "Background chat import failed");
                let _ = this.update(cx, |ws, cx| {
                    ws.set_info(tr!("app.import_chats.background_failed"));
                    cx.notify();
                });
                continue;
            };
            if report.imported.is_empty() {
                continue;
            }
            let _ = this.update(cx, |ws, cx| {
                record_import_report(ws, report, run.clone(), cx);
            });
        }
    })
    .detach();
}

/// Clones share a cancellation flag whose address identifies the run.
/// Closing the sender signals that its last in-flight report has been recorded.
#[derive(Clone, Debug)]
pub(crate) struct ImportRun {
    cancelled: std::rc::Rc<std::cell::Cell<bool>>,
    finished: async_channel::Receiver<()>,
}
impl ImportRun {
    fn new() -> (async_channel::Sender<()>, Self) {
        let (sender, finished) = async_channel::bounded(1);
        (
            sender,
            Self {
                cancelled: std::rc::Rc::default(),
                finished,
            },
        )
    }
}

pub(crate) fn record_import_report(
    ws: &mut CresoWorkspace,
    report: ImportChatsReport,
    run: ImportRun,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if report.imported.is_empty() {
        return;
    }
    if let Some(existing) = &mut ws.modal.import_notice {
        existing.add_report(report, run);
    } else {
        ws.modal.import_notice = Some(ImportToastState::from_report(report, run));
    }
    cx.notify();
}
