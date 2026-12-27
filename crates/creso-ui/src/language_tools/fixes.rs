//! Quick fixes of language tool problems: in the editor's code action menu (⌘. / Ctrl+.) and in
//! its context menu, applied as one undo step after the revision check.

use std::ops::Range;
use std::rc::Rc;

use creso_core::DocumentId;
use gpui_kit::component::input::{CodeActionProvider, EditorState};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{Action, App, Context, Entity, Result, SharedString, Task, WeakEntity, Window};
use lsp_types::{CodeAction, CodeActionKind};

use crate::workspace::CresoWorkspace;

/// Applies a fix in the editor of document `doc`.
#[derive(Action, Clone, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub(crate) struct ApplyLanguageFix {
    pub(crate) doc: u64,
    pub(crate) fix: FixRef,
}

/// Names one fix: the report it came from, its problem and its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FixRef {
    pub(crate) serial: u64,
    pub(crate) diagnostic: usize,
    pub(crate) fix: usize,
}

/// One offered fix and its title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OfferedFix {
    pub(crate) fix: FixRef,
    pub(crate) title: String,
}

/// The fixes of the problems that touch `range` in the editor of `doc_id`, while the text is
/// still at the revision they were reported for.
pub(crate) fn fixes_at(
    ws: &CresoWorkspace,
    doc_id: DocumentId,
    range: &Range<usize>,
) -> Vec<OfferedFix> {
    let Some(tools) = ws
        .editors
        .get(&doc_id)
        .and_then(|slot| slot.language.as_ref())
    else {
        return Vec::new();
    };
    let diagnostics = &tools.diagnostics;
    if !diagnostics.fixes_apply() {
        return Vec::new();
    }
    let serial = diagnostics.serial();
    diagnostics
        .items()
        .iter()
        .enumerate()
        .filter(|(_, item)| touches(&item.range, range))
        .flat_map(|(diagnostic, item)| {
            item.fixes
                .iter()
                .enumerate()
                .map(move |(fix, offered)| OfferedFix {
                    fix: FixRef {
                        serial,
                        diagnostic,
                        fix,
                    },
                    title: offered.title.clone(),
                })
        })
        .collect()
}

/// Whether a problem at `item` touches the selection or cursor `range`.
const fn touches(item: &Range<usize>, range: &Range<usize>) -> bool {
    // An empty problem covers the character after it.
    let end = if item.end > item.start {
        item.end
    } else {
        item.start + 1
    };
    if range.start == range.end {
        let cursor = range.start;
        item.start <= cursor && cursor <= item.end
    } else {
        item.start < range.end && range.start < end
    }
}

/// Adds the fixes at `range` to the editor's context menu.
pub(crate) fn add_fix_items(
    ws: &CresoWorkspace,
    menu: NativeMenu,
    doc_id: DocumentId,
    range: &Range<usize>,
) -> NativeMenu {
    let fixes = fixes_at(ws, doc_id, range);
    if fixes.is_empty() {
        return menu;
    }
    fixes.into_iter().fold(menu.separator(), |menu, offered| {
        menu.menu(
            offered.title,
            Box::new(ApplyLanguageFix {
                doc: doc_id.raw(),
                fix: offered.fix,
            }),
        )
    })
}

/// [`ApplyLanguageFix`] handler.
pub(crate) fn on_apply_fix(
    ws: &mut CresoWorkspace,
    action: &ApplyLanguageFix,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    apply_fix(ws, DocumentId::new(action.doc), action.fix, window, cx);
}

/// Applies a fix as one undo step, or says why it no longer fits the text.
fn apply_fix(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    fix: FixRef,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(slot) = ws.editors.get(&doc_id) else {
        return;
    };
    let Some(tools) = slot.language.as_ref() else {
        return;
    };
    let editor = slot.state.read(cx);
    let result = if editor.is_editable() {
        tools
            .diagnostics
            .fix_edits(fix.serial, fix.diagnostic, fix.fix, editor.text())
    } else {
        Err(tr!("language_tools.fixes.the_text_is_read_only"))
    };
    match result {
        Ok(edits) => {
            let state = slot.state.clone();
            state.update(cx, |editor, cx| editor.apply_edits(&edits, window, cx));
        }
        Err(message) => {
            ws.set_error(message);
            cx.notify();
        }
    }
}

/// Offers the fixes in the editor's code action menu.
pub(crate) struct FixProvider {
    id: SharedString,
    doc_id: DocumentId,
    workspace: WeakEntity<CresoWorkspace>,
}

impl CodeActionProvider for FixProvider {
    fn id(&self) -> SharedString {
        self.id.clone()
    }

    fn code_actions(
        &self,
        _: Entity<EditorState>,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<CodeAction>>> {
        let fixes = self
            .workspace
            .upgrade()
            .map_or_else(Vec::new, |ws| fixes_at(ws.read(cx), self.doc_id, &range));
        let actions = fixes
            .into_iter()
            .map(|offered| CodeAction {
                title: offered.title,
                kind: Some(CodeActionKind::QUICKFIX),
                data: Some(serde_json::json!([
                    offered.fix.serial,
                    offered.fix.diagnostic,
                    offered.fix.fix
                ])),
                ..CodeAction::default()
            })
            .collect();
        Task::ready(Ok(actions))
    }

    fn perform_code_action(
        &self,
        _: Entity<EditorState>,
        action: CodeAction,
        _: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<()>> {
        let Some((serial, diagnostic, fix)) = action
            .data
            .and_then(|data| serde_json::from_value::<(u64, usize, usize)>(data).ok())
        else {
            return Task::ready(Ok(()));
        };
        let workspace = self.workspace.clone();
        let doc_id = self.doc_id;
        // The editor is being updated right now; apply once that update ends.
        window.defer(cx, move |window, cx| {
            let _ = workspace.update(cx, |ws, cx| {
                let fix = FixRef {
                    serial,
                    diagnostic,
                    fix,
                };
                apply_fix(ws, doc_id, fix, window, cx);
            });
        });
        Task::ready(Ok(()))
    }
}

/// Registers the fix provider on `editor`.
pub(super) fn install_provider(
    editor: &Entity<EditorState>,
    doc_id: DocumentId,
    workspace: WeakEntity<CresoWorkspace>,
    cx: &mut App,
) -> Rc<FixProvider> {
    let provider = Rc::new(FixProvider {
        id: SharedString::from(format!("language-tools-{}", doc_id.raw())),
        doc_id,
        workspace,
    });
    let installed: Rc<dyn CodeActionProvider> = provider.clone();
    editor.update(cx, |editor, _| {
        editor.lsp_mut().code_action_providers.push(installed);
    });
    provider
}

/// Removes the fix provider from `editor`.
pub(super) fn remove_provider(editor: &Entity<EditorState>, provider: &FixProvider, cx: &mut App) {
    editor.update(cx, |editor, _| {
        editor
            .lsp_mut()
            .code_action_providers
            .retain(|installed| installed.id() != provider.id);
    });
}

#[cfg(test)]
mod tests {
    use super::touches;

    #[test]
    fn cursors_touch_problems_at_their_ends_and_selections_overlap_them() {
        assert!(touches(&(2..5), &(2..2)));
        assert!(touches(&(2..5), &(5..5)));
        assert!(!touches(&(2..5), &(6..6)));
        assert!(touches(&(2..5), &(0..3)));
        assert!(!touches(&(2..5), &(5..8)));
        // An empty problem counts as one character.
        assert!(touches(&(4..4), &(3..5)));
        assert!(!touches(&(4..4), &(0..4)));
    }
}
