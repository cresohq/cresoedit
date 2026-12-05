//! The Git sidebar as a retained view drawn from a pushed [`GitPanelModel`].
//!
//! [`GitPanelView`] never reads the workspace while rendering, so typing in an editor (which
//! notifies the workspace) does not redraw it. Its handlers reach the workspace through a weak
//! handle, which records nothing.

use gpui_kit::{
    App, Context, IntoElement, ParentElement as _, Render, Styled as _, WeakEntity, Window, div,
};

use super::model::GitPanelModel;
use crate::workspace::CresoWorkspace;

pub(crate) struct GitPanelView {
    workspace: WeakEntity<CresoWorkspace>,
    model: Option<GitPanelModel>,
}

impl GitPanelView {
    pub(crate) const fn new(workspace: WeakEntity<CresoWorkspace>) -> Self {
        Self {
            workspace,
            model: None,
        }
    }

    /// Redraws only when what the panel shows changed.
    pub(crate) fn set_model(&mut self, model: GitPanelModel, cx: &mut Context<'_, Self>) {
        if self.model.as_ref() != Some(&model) {
            self.model = Some(model);
            cx.notify();
        }
    }
}

impl Render for GitPanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("GitPanelView");
        // The cached slot does not stretch its content: fill it.
        let body = div().flex().flex_col().gap_2().size_full();
        let Some(model) = self.model.as_ref() else {
            return body;
        };
        let panel = GitPanelCx {
            model,
            workspace: &self.workspace,
        };
        body.child(panel.render_git_panel(cx))
    }
}

/// What the Git panel's render helpers draw from: the pushed model, and the workspace handle
/// their listeners update.
pub(super) struct GitPanelCx<'a> {
    pub(super) model: &'a GitPanelModel,
    workspace: &'a WeakEntity<CresoWorkspace>,
}

impl GitPanelCx<'_> {
    pub(super) fn workspace(&self) -> WeakEntity<CresoWorkspace> {
        self.workspace.clone()
    }

    /// Like `Context::listener` on the workspace, without reading it while drawing.
    pub(super) fn listener<E: ?Sized>(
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
