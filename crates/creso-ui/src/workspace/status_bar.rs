//! Cached status bar. Workspace actions are forwarded only from input handlers.

pub(super) mod hold;
mod model;
mod progress;
mod remote_badge;
mod render;

use creso_core::DocumentId;
use creso_extension_api::language::ColorDecoration;
use gpui_kit::component::input::EditorState;
use gpui_kit::{App, AppContext, Context, Entity, Subscription, WeakEntity, Window};

use super::{CresoWorkspace, StatusNotice};
use crate::agent_panel::AgentStatusBadge;
use crate::window_frame::WindowFrame;
use model::StatusBarModel;
pub(crate) use progress::ProgressLine;

/// What shows the state of the window: the status bar and the upper window corners.
pub(crate) struct WorkspaceStatus {
    pub(super) view: Entity<StatusBarView>,
    /// What the bars at the upper window corners read.
    pub(crate) window_frame: Entity<WindowFrame>,
    pub(super) notice: Option<StatusNotice>,
    /// Until when `notice` stays over format and save messages ([`hold`]).
    pub(super) notice_held_until: Option<std::time::Instant>,
    pub(crate) badge: AgentStatusBadge,
}

impl WorkspaceStatus {
    /// What the notice in the status bar says.
    pub(crate) fn message(&self) -> Option<&str> {
        self.notice.as_ref().map(|notice| notice.message.as_str())
    }

    pub(super) fn new(
        notice: Option<StatusNotice>,
        window_frame: Entity<WindowFrame>,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> Self {
        let workspace = cx.weak_entity();
        let view = cx.new(|_| StatusBarView {
            workspace,
            model: None,
            editor: None,
            cursor: CursorStatus::default(),
            progress: Vec::new(),
        });
        Self {
            view,
            window_frame,
            notice,
            notice_held_until: None,
            badge: AgentStatusBadge::Idle(0),
        }
    }

    /// Keeps the status bar in sync with every workspace notification, starting after mount.
    pub(super) fn install(
        subscriptions: &mut Vec<Subscription>,
        window: &Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) {
        subscriptions.push(cx.observe_self(Self::sync));
        cx.defer_in(window, |ws, _, cx| Self::sync(ws, cx));
    }

    pub(super) fn sync(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
        Self::prepare(ws, cx).apply(cx);
    }

    /// Reads what the status bar shows. [`StatusUpdate::apply`] writes it to the bar's own
    /// entity, outside of any workspace update, so the write cannot dirty views of the workspace.
    pub(super) fn prepare(ws: &CresoWorkspace, cx: &App) -> StatusUpdate {
        let editor = ws
            .active_focused_doc_id()
            .and_then(|id| ws.editors.get(&id))
            .map(|slot| slot.state.clone());
        StatusUpdate {
            model: StatusBarModel::from_workspace(ws, cx),
            cursor: CursorStatus::read(ws, editor.as_ref(), cx),
            editor,
            view: ws.status.view.clone(),
        }
    }
}

/// A status bar state read from the workspace, not yet shown.
pub(super) struct StatusUpdate {
    model: StatusBarModel,
    editor: Option<Entity<EditorState>>,
    cursor: CursorStatus,
    view: Entity<StatusBarView>,
}

impl StatusUpdate {
    pub(super) fn apply(self, cx: &mut App) {
        let Self {
            model,
            editor,
            cursor,
            view,
        } = self;
        view.update(cx, |bar, cx| {
            if bar.editor.as_ref().map(|(editor, _)| editor) != editor.as_ref() {
                bar.editor = editor.map(|editor| {
                    let subscription = cx.observe(&editor, |bar, editor, cx| {
                        if let Some(ws) = bar.workspace.upgrade() {
                            let next = CursorStatus::read(ws.read(cx), Some(&editor), cx);
                            if next != bar.cursor {
                                bar.cursor = next;
                                cx.notify();
                            }
                        }
                    });
                    (editor, subscription)
                });
            }
            if bar.model.as_ref() != Some(&model) || bar.cursor != cursor {
                bar.model = Some(model);
                bar.cursor = cursor;
                cx.notify();
            }
        });
    }
}

#[derive(Default, PartialEq, Eq)]
struct CursorStatus {
    position: Option<(u32, u32)>,
    color: Option<(DocumentId, ColorDecoration)>,
}

impl CursorStatus {
    fn read(ws: &CresoWorkspace, editor: Option<&Entity<EditorState>>, cx: &App) -> Self {
        let position = editor
            .filter(|_| ws.config.status_bar.cursor_position)
            .map(|editor| {
                let pos = editor.read(cx).cursor_position();
                (pos.line, pos.character)
            });
        Self {
            position,
            color: ws.active_color_under_cursor(cx),
        }
    }
}

pub(super) struct StatusBarView {
    workspace: WeakEntity<CresoWorkspace>,
    model: Option<StatusBarModel>,
    editor: Option<(Entity<EditorState>, Subscription)>,
    cursor: CursorStatus,
    /// Extension requests that report progress ([`progress`]).
    progress: Vec<ProgressLine>,
}

impl StatusBarView {
    fn listener<E: ?Sized>(
        &self,
        handler: impl Fn(&mut CresoWorkspace, &E, &mut Window, &mut Context<'_, CresoWorkspace>)
        + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        let workspace = self.workspace.clone();
        move |event, window, cx| {
            let _ = workspace.update(cx, |ws, cx| handler(ws, event, window, cx));
        }
    }
}
