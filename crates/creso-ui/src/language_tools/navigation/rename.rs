//! Rename Symbol (F2): asks for the new name, sends it to the tool that follows the focused
//! file, checks the answer and shows the preview; applies it only after the preview is
//! confirmed (see [`super::apply`]).

use std::sync::Arc;

use creso_core::DocumentId;
use creso_extension_api::language::WorkspaceEdit;
use creso_extension_api::language::navigation::valid_new_name;
use creso_extensions::language_tools::{LanguageTools, PositionRequest};
use creso_kit::component::input::{Rope, RopeExt as _};
use creso_kit::{App, AppContext as _, Context, Window};

use super::apply::{self, DiskWrite, Now};
use super::rename_plan::{self, PlanError, PlannedFile, RenamePlan, Source, Target, content_hash};
use super::rename_view::{RenameInput, RenameInputEvent, RenamePreview, RenamePreviewEvent};
use super::text::FileText;
use super::{NavigationModal, RenameSymbol, focused_cursor, offers, tool_revision, track};
use crate::language_tools::worker::Command;
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

type WorkspaceCx<'a> = Context<'a, CresoWorkspace>;

/// [`RenameSymbol`] handler: opens the name input.
pub(crate) fn on_rename_symbol(
    ws: &mut CresoWorkspace,
    _: &RenameSymbol,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let Some((doc_id, offset)) =
        focused_cursor(ws, cx).filter(|(doc_id, _)| offers(ws, *doc_id, None))
    else {
        ws.set_info(tr!(
            "language_tools.rename.no_extension_offers_rename_for_this"
        ));
        cx.notify();
        return;
    };
    let name = ws.editors.get(&doc_id).map_or_else(String::new, |slot| {
        slot.state.read(cx).text().word_at(offset)
    });
    let at = tool_revision(ws, doc_id);
    let view = cx.new(|cx| RenameInput::new(&name, window, cx));
    let subscription = cx.subscribe_in(
        &view,
        window,
        move |ws, _, event: &RenameInputEvent, window, cx| match event {
            RenameInputEvent::Submit(name) => {
                submit(ws, doc_id, (offset, at), name, window, cx);
            }
            RenameInputEvent::Cancel => ws.dismiss_modal(window, cx),
        },
    );
    let focus = view.read(cx).focus_handle(cx);
    ws.present_modal(
        ActiveModal::Navigation(NavigationModal::RenameInput {
            view,
            _subscription: subscription,
        }),
        Some(focus),
        window,
        cx,
    );
}

/// Sends the rename with `name` and waits for the edits.
fn submit(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    (offset, at): (usize, Option<(u64, u64)>),
    name: &str,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let name = name.trim();
    if !valid_new_name(name) {
        ws.set_error(tr!("language_tools.rename.enter_a_name_on_one_line"));
        cx.notify();
        return;
    }
    ws.dismiss_modal(window, cx);
    if !same_revision(at, tool_revision(ws, doc_id)) {
        ws.set_error(tr!(
            "language_tools.rename.the_file_changed_while_you_entered"
        ));
        cx.notify();
        return;
    }
    let Some((reply, host, extension)) = send_rename(ws, doc_id, offset, name, cx) else {
        ws.set_info(tr!(
            "language_tools.rename.no_extension_offers_rename_for_this"
        ));
        cx.notify();
        return;
    };
    ws.set_info(tr!("language_tools.rename.renaming", extension));
    cx.notify();
    let task = cx.spawn_in(window, async move |this, cx| {
        let answer = reply.recv().await.unwrap_or_else(|_| {
            Err(String::from(tr!(
                "language_tools.shared.the_extension_stopped"
            )))
        });
        let answer = match answer {
            Ok(Some(answer)) => answer,
            Ok(None) => {
                let _ = this.update(cx, |ws, cx| {
                    ws.set_info(tr!("language_tools.rename.nothing_to_rename_here"));
                    cx.notify();
                });
                return;
            }
            Err(error) => {
                let _ = this.update(cx, |ws, cx| {
                    ws.set_error(tr!("language_tools.rename.rename_symbol", extension, error));
                    cx.notify();
                });
                return;
            }
        };
        let Ok((gathered, root)) = this.update(cx, |ws, cx| {
            (gather(ws, &answer, &host, cx), super::project_root(ws))
        }) else {
            return;
        };
        let planned = cx
            .background_executor()
            .spawn(async move {
                let sources: Vec<Source> = gathered.into_iter().map(Gathered::load).collect();
                rename_plan::plan(&answer, &sources, root.as_deref())
            })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| match planned {
            Ok(plan) if plan.files.is_empty() => {
                ws.set_info(tr!("language_tools.rename.nothing_to_rename_here"));
                cx.notify();
            }
            Ok(plan) => open_preview(ws, plan, host, window, cx),
            Err(error) => {
                ws.set_error(error.to_string());
                cx.notify();
            }
        });
    });
    track(ws, task);
}

/// Whether the cursor offset captured with `before` still points into the same text.
pub(crate) fn same_revision(before: Option<(u64, u64)>, now: Option<(u64, u64)>) -> bool {
    before.is_some() && before == now
}

type RenameReply = async_channel::Receiver<Result<Option<WorkspaceEdit>, String>>;

/// Sends the rename to the tool that follows `doc_id`, after its waiting edits.
fn send_rename(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    offset: usize,
    name: &str,
    cx: &App,
) -> Option<(RenameReply, Arc<LanguageTools>, Arc<str>)> {
    let slot = ws.editors.get_mut(&doc_id)?;
    let text = slot.state.read(cx).text().clone();
    let tools = slot.language.as_mut()?;
    if !tools.host.offers_rename(tools.document) {
        return None;
    }
    if tools.has_pending() {
        crate::language_tools::send_pending(tools, doc_id, text, cx);
    }
    let (reply, receiver) = async_channel::bounded(1);
    tools.send(Command::Rename {
        request: PositionRequest {
            document: tools.document,
            revision: tools.diagnostics.revision(),
            offset,
        },
        new_name: name.to_owned(),
        reply,
    });
    Some((
        receiver,
        Arc::clone(&tools.host),
        Arc::clone(&tools.extension),
    ))
}

/// What the UI knows about one file of the answer; disk reads follow off the UI thread.
enum Gathered {
    Followed {
        doc_id: DocumentId,
        revision: u64,
        text: Rope,
    },
    Open {
        doc_id: DocumentId,
        path: std::path::PathBuf,
        text: Rope,
    },
    Closed {
        path: std::path::PathBuf,
        /// The extension expects an open file: the plan rejects it without reading.
        expects_open: bool,
    },
}

impl Gathered {
    /// Reads what is on disk. Blocks.
    fn load(self) -> Source {
        match self {
            Self::Followed {
                doc_id,
                revision,
                text,
            } => Source::Followed {
                doc_id,
                revision,
                text: text.to_string(),
            },
            Self::Open { doc_id, path, text } => Source::Open {
                doc_id,
                text: text.to_string(),
                disk: apply::read_for_preview(&path).0,
            },
            Self::Closed {
                expects_open: true, ..
            } => Source::Closed {
                disk: FileText::Missing,
                stamp: None,
            },
            Self::Closed { path, .. } => {
                let (disk, stamp) = apply::read_for_preview(&path);
                Source::Closed { disk, stamp }
            }
        }
    }
}

/// The state of every file of `answer` in the editor.
fn gather(
    ws: &CresoWorkspace,
    answer: &WorkspaceEdit,
    host: &Arc<LanguageTools>,
    cx: &App,
) -> Vec<Gathered> {
    answer
        .files
        .iter()
        .map(|file| {
            let path = super::text::location_path(&file.path);
            let open = ws
                .tabs
                .document_id_for_path(&path)
                .and_then(|doc_id| Some((doc_id, ws.editors.get(&doc_id)?)));
            let Some((doc_id, slot)) = open else {
                return Gathered::Closed {
                    path,
                    expects_open: file.revision.is_some(),
                };
            };
            let text = slot.state.read(cx).text().clone();
            match slot.language.as_ref() {
                Some(tools) if file.revision.is_some() && Arc::ptr_eq(&tools.host, host) => {
                    Gathered::Followed {
                        doc_id,
                        revision: tools.diagnostics.revision(),
                        text,
                    }
                }
                _ => Gathered::Open { doc_id, path, text },
            }
        })
        .collect()
}

/// Shows the preview of a checked rename.
fn open_preview(
    ws: &mut CresoWorkspace,
    plan: RenamePlan,
    host: Arc<LanguageTools>,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let view = cx.new(|cx| RenamePreview::new(plan, cx));
    let subscription = cx.subscribe_in(
        &view,
        window,
        move |ws, view, event: &RenamePreviewEvent, window, cx| match event {
            RenamePreviewEvent::Apply => {
                let plan = view.read(cx).plan().clone();
                ws.dismiss_modal(window, cx);
                apply_plan(ws, &plan, &host, window, cx);
            }
            RenamePreviewEvent::Cancel => ws.dismiss_modal(window, cx),
        },
    );
    ws.set_info(tr!("language_tools.rename.review_the_rename_and_apply_it"));
    let focus = view.read(cx).focus_handle.clone();
    ws.present_modal(
        ActiveModal::Navigation(NavigationModal::RenamePreview {
            view,
            _subscription: subscription,
        }),
        Some(focus),
        window,
        cx,
    );
}

/// The state of a planned file now.
fn now(ws: &CresoWorkspace, file: &PlannedFile, host: &Arc<LanguageTools>, cx: &App) -> Now {
    let slot = match file.target {
        Target::Editor { doc_id, .. } => ws.editors.get(&doc_id),
        Target::Disk { .. } => ws
            .tabs
            .document_id_for_path(&file.path)
            .and_then(|doc_id| ws.editors.get(&doc_id)),
    };
    let Some(slot) = slot else {
        return Now::Closed;
    };
    let editor = slot.state.read(cx);
    Now::Editor {
        tool: slot
            .language
            .as_ref()
            .filter(|tools| Arc::ptr_eq(&tools.host, host))
            .map(|tools| tools.diagnostics.revision()),
        hash: content_hash(editor.text().chunks()),
        editable: editor.is_editable(),
    }
}

/// Applies a confirmed rename: checks all open files first, then edits them (one undo step
/// each, nothing saved) and rewrites the other files off the UI thread.
fn apply_plan(
    ws: &mut CresoWorkspace,
    plan: &RenamePlan,
    host: &Arc<LanguageTools>,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    if let Err(error) = apply::check(plan, |file| now(ws, file, host, cx)) {
        report_error(ws, &error, cx);
        return;
    }
    for file in &plan.files {
        if let Target::Editor { doc_id, .. } = file.target
            && let Some(slot) = ws.editors.get(&doc_id)
        {
            let state = slot.state.clone();
            state.update(cx, |editor, cx| editor.apply_edits(&file.edits, window, cx));
        }
    }
    let writes: Vec<DiskWrite> = apply::disk_writes(plan);
    if writes.is_empty() {
        finish(ws, plan, &[], cx);
        return;
    }
    let plan = plan.clone();
    // Not cancelled by a later command: the user confirmed these writes.
    cx.spawn(async move |this, cx| {
        let failures = cx
            .background_executor()
            .spawn(async move {
                writes
                    .iter()
                    .filter_map(|write| {
                        apply::rewrite(write)
                            .err()
                            .map(|why| (write.label.clone(), why))
                    })
                    .collect::<Vec<_>>()
            })
            .await;
        let _ = this.update(cx, |ws, cx| finish(ws, &plan, &failures, cx));
    })
    .detach();
}

fn finish(
    ws: &mut CresoWorkspace,
    plan: &RenamePlan,
    failures: &[(String, String)],
    cx: &mut WorkspaceCx<'_>,
) {
    let (message, failed) = apply::report(plan, failures);
    if failed {
        ws.set_error(message);
    } else {
        ws.set_info(message);
    }
    cx.notify();
}

fn report_error(ws: &mut CresoWorkspace, error: &PlanError, cx: &mut WorkspaceCx<'_>) {
    ws.set_error(error.to_string());
    cx.notify();
}
