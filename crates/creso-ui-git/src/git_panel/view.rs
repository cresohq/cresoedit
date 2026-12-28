//! The Git sidebar as a retained view drawn from a pushed [`GitPanelModel`].
//!
//! [`GitPanelView`] never reads the workspace while rendering, so typing in an editor (which
//! notifies the workspace) does not redraw it. Its handlers reach the workspace through a weak
//! handle, which records nothing.

use creso_kit::{
    App, ClickEvent, Context, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Stateful, Styled as _, Window, div,
};
use creso_ui_shared::render_span;
use std::path::PathBuf;

use super::host::{GitPanelAction, GitPanelHost};
use super::model::{GitPanelModel, GitRepoModel};

#[derive(Debug)]
pub struct GitPanelView {
    host: GitPanelHost,
    model: Option<GitPanelModel>,
}

impl GitPanelView {
    pub const fn new(host: GitPanelHost) -> Self {
        Self { host, model: None }
    }

    /// Redraws only when what the panel shows changed.
    pub fn set_model(&mut self, model: GitPanelModel, cx: &mut Context<'_, Self>) {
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
            host: &self.host,
        };
        body.child(panel.render_git_panel(cx))
    }
}

/// What the Git panel's render helpers draw from: the pushed model, and the workspace handle
/// their listeners update.
pub(super) struct GitPanelCx<'a> {
    pub(super) model: &'a GitPanelModel,
    host: &'a GitPanelHost,
}

impl GitPanelCx<'_> {
    pub(super) fn host(&self) -> GitPanelHost {
        self.host.clone()
    }

    /// Click handler that runs `action` on the repository of `view`.
    pub(super) fn on_repo(
        &self,
        view: &GitRepoModel,
        action: fn(PathBuf) -> GitPanelAction<'static>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let root = view.root();
        self.host.on_click(move || action(root.clone()))
    }

    pub(super) fn listener<E: ?Sized>(
        &self,
        handler: impl Fn(&GitPanelHost, &E, &mut Window, &mut App) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        let host = self.host.clone();
        move |event, window, cx| handler(&host, event, window, cx)
    }
}

/// A text button in the banners and questions of the panel.
pub(super) fn small_button(
    id: (&'static str, usize),
    label: &'static str,
    color: Hsla,
) -> Stateful<Div> {
    div()
        .id(id)
        .px_2()
        .py_0p5()
        .rounded_sm()
        .text_xs()
        .text_color(color)
        .cursor_pointer()
        .child(label)
}
