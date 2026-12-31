//! Corner toast summarizing imported chats with **Show** (opens archive) and **Undo**.

use std::path::PathBuf;

use creso_agents::ExternalTool;
use creso_chats_client::protocol::{
    Answer, Command, ImportChatsReport, ImportCommand, ImportedChatRecord, UndoImportChat,
};
use creso_kit::{Context, IntoElement, StatefulInteractiveElement, Window};
use creso_ui_agents::chats;
use creso_ui_shared::toast_card::{action_button, close_button, toast_card};

use crate::workspace::CresoWorkspace;

/// One project's chats imported in a notice batch.
#[derive(Debug, Clone)]
pub(crate) struct ImportBatch {
    pub(crate) project: PathBuf,
    pub(crate) imported: Vec<ImportedChatRecord>,
}

/// Active corner toast reporting a completed external chat import.
#[derive(Debug, Clone)]
pub(crate) struct ImportToastState {
    pub(crate) batches: Vec<ImportBatch>,
    pub(crate) undoing: bool,
}

impl ImportToastState {
    pub(crate) fn from_report(report: ImportChatsReport) -> Self {
        Self {
            batches: vec![ImportBatch {
                project: report.project,
                imported: report.imported,
            }],
            undoing: false,
        }
    }

    pub(crate) fn add_report(&mut self, report: ImportChatsReport) {
        if let Some(existing) = self
            .batches
            .iter_mut()
            .find(|batch| batch.project == report.project)
        {
            existing.imported.extend(report.imported);
        } else {
            self.batches.push(ImportBatch {
                project: report.project,
                imported: report.imported,
            });
        }
    }

    #[must_use]
    pub(crate) fn total_imported(&self) -> usize {
        self.batches.iter().map(|b| b.imported.len()).sum()
    }

    /// Formats the per-tool breakdown, e.g. `"Claude Code 12, Antigravity 5"`.
    #[must_use]
    pub(crate) fn tool_breakdown(&self) -> String {
        format_tool_breakdown(
            self.batches
                .iter()
                .flat_map(|batch| batch.imported.iter().map(|rec| rec.tool)),
        )
    }

    /// Formats the full one-line summary, e.g. `"Imported 17 chats: Claude Code 12, Antigravity 5"`.
    #[must_use]
    pub(crate) fn summary_line(&self) -> String {
        let total = self.total_imported();
        let breakdown = self.tool_breakdown();
        tr_n!(
            "app.import_chats.imported_summary",
            total,
            breakdown = breakdown
        )
    }
}

/// Aggregates counts by tool in canonical order (`Claude Code`, `Codex`, `Antigravity`).
#[must_use]
pub(crate) fn format_tool_breakdown(tools: impl IntoIterator<Item = ExternalTool>) -> String {
    let mut counts = [0usize; 3];
    for tool in tools {
        let idx = match tool {
            ExternalTool::ClaudeCode => 0,
            ExternalTool::Codex => 1,
            ExternalTool::Antigravity => 2,
        };
        if let Some(slot) = counts.get_mut(idx) {
            *slot = slot.saturating_add(1);
        }
    }
    let parts: Vec<String> = ExternalTool::ALL
        .iter()
        .zip(counts)
        .filter(|(_, count)| *count > 0)
        .map(|(tool, count)| format!("{} {count}", tool.display_name()))
        .collect();
    parts.join(tr!("common.list_separator"))
}

/// Renders the corner import notice toast when present.
pub(crate) fn render_import_toast(
    ws: &CresoWorkspace,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<impl IntoElement> {
    let state = ws.modal.import_notice.as_ref()?;
    let total = state.total_imported();
    if total == 0 {
        return None;
    }

    let close =
        close_button("import-chats-toast-dismiss", cx).on_click(cx.listener(|this, _, _, cx| {
            cx.stop_propagation();
            this.modal.import_notice = None;
            cx.notify();
        }));
    let undo_label = if state.undoing {
        tr!("app.import_chats.undoing")
    } else {
        tr!("common.undo")
    };
    let undo = action_button("import-chats-toast-undo", undo_label, false, cx).on_click(
        cx.listener(|this, _, window, cx| {
            cx.stop_propagation();
            undo_import_from_toast(this, window, cx);
        }),
    );
    let show = action_button(
        "import-chats-toast-show",
        tr!("app.import_chats.show"),
        true,
        cx,
    )
    .on_click(cx.listener(|this, _, window, cx| {
        cx.stop_propagation();
        show_imported_archive(this, window, cx);
    }));

    Some(toast_card(
        "import-chats-toast",
        tr_n!("app.import_chats.imported_title", total),
        state.summary_line(),
        Some(close),
        vec![undo, show],
        cx,
    ))
}

fn show_imported_archive(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(state) = &ws.modal.import_notice else {
        return;
    };
    let current_root = ws.explorer.root_path();
    let target_project = state
        .batches
        .iter()
        .find(|batch| {
            current_root.is_some_and(|root| super::same_project_path(root, &batch.project))
        })
        .or_else(|| state.batches.first())
        .map(|batch| batch.project.clone());

    let Some(project) = target_project else {
        return;
    };

    if current_root.is_some_and(|root| super::same_project_path(root, &project)) {
        ws.open_chat_archive(cx);
    } else {
        ws.modal.open_archive_for_project = Some(project.clone());
        ws.open_project_async(&project, window, cx);
    }
}

fn undo_import_from_toast(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let batches = {
        let Some(state) = &mut ws.modal.import_notice else {
            return;
        };
        if state.undoing {
            return;
        }
        state.undoing = true;
        state.batches.clone()
    };
    cx.notify();

    cx.spawn_in(window, async move |this, cx| {
        let mut total_removed = 0usize;
        let mut total_kept = 0usize;

        for batch in batches {
            let chats: Vec<UndoImportChat> = batch
                .imported
                .into_iter()
                .map(|rec| UndoImportChat {
                    chat_id: rec.chat_id,
                    message_count: rec.message_count,
                })
                .collect();
            let Ok(rx) = cx.update(|_, cx| {
                chats::answer(
                    Command::Import(ImportCommand::UndoImport {
                        project: batch.project,
                        chats,
                    }),
                    cx,
                )
            }) else {
                continue;
            };
            if let Ok(Ok(Answer::UndoneImport(report))) = rx.recv().await {
                total_removed = total_removed.saturating_add(report.removed);
                total_kept = total_kept.saturating_add(report.kept);
            }
        }

        let _ = this.update(cx, |ws, cx| {
            ws.modal.import_notice = None;
            if total_removed > 0 && total_kept > 0 {
                ws.set_info(tr_n!(
                    "app.import_chats.undone_with_kept",
                    total_removed,
                    kept = total_kept
                ));
            } else if total_kept > 0 {
                ws.set_info(tr_n!("app.import_chats.undone_all_kept", total_kept));
            } else if total_removed > 0 {
                ws.set_info(tr_n!("app.import_chats.undone_removed", total_removed));
            }
            cx.notify();
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use creso_agents::ExternalTool;

    use super::format_tool_breakdown;

    #[test]
    fn breakdown_orders_tools_canonically_and_omits_zeroes() {
        let items = [
            ExternalTool::Antigravity,
            ExternalTool::ClaudeCode,
            ExternalTool::Antigravity,
            ExternalTool::ClaudeCode,
            ExternalTool::ClaudeCode,
        ];
        assert_eq!(format_tool_breakdown(items), "Claude Code 3, Antigravity 2");
        assert_eq!(format_tool_breakdown([]), "");
    }
}
