//! Settings → Workspace Profiles: save the current setup as a profile, switch, rename, update
//! and remove profiles. Its own entity, created when the page opens, so nothing here runs while
//! the page is closed. It reads no workspace while drawing: the window's project and id are
//! captured when the page opens.

use creso_ui_shared::localized_input::LocalizedPlaceholder as _;
use std::path::PathBuf;

use creso_core::workspace_profiles::WorkspaceProfile;
use creso_kit::component::input::{InputEvent, InputState};
use creso_kit::{
    App, AppContext as _, Context, Entity, Subscription, WeakEntity, Window, WindowId,
};

use super::{bridge, registry};
use crate::workspace::CresoWorkspace;

/// The profile being renamed and its name field.
pub(super) struct RenameForm {
    pub(super) id: String,
    pub(super) input: Entity<InputState>,
    _subscription: Subscription,
}

/// The editor entity shown on the Settings → Workspace Profiles page.
pub(crate) struct ProfileEditor {
    workspace: WeakEntity<CresoWorkspace>,
    window_id: WindowId,
    /// Project of the window when the page opened; its assignment is the window's profile.
    pub(super) root: Option<PathBuf>,
    pub(super) new_name: Entity<InputState>,
    pub(super) rename: Option<RenameForm>,
    /// Id of a profile whose Remove button was clicked once (click again to confirm).
    pub(super) confirm_remove: Option<String>,
    pub(super) error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl ProfileEditor {
    pub(crate) fn new(
        workspace: WeakEntity<CresoWorkspace>,
        window_id: WindowId,
        root: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let new_name = cx.new(|cx| {
            InputState::new(window, cx).localized_placeholder(
                || tr!("app.editor.profile_name"),
                window,
                cx,
            )
        });
        let subscription = cx.subscribe_in(
            &new_name,
            window,
            |editor, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => editor.create(window, cx),
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        Self {
            workspace,
            window_id,
            root,
            new_name,
            rename: None,
            confirm_remove: None,
            error: None,
            _subscriptions: vec![subscription],
        }
    }

    /// The profile of this window (its project's, or its own choice without a project).
    pub(super) fn active_id(&self, cx: &App) -> Option<String> {
        let registry = registry::registry(cx)?;
        let profile = self.root.as_ref().map_or_else(
            || registry.window_choice(self.window_id),
            |root| registry.store.assigned(root),
        );
        profile.map(|profile| profile.id.clone())
    }

    /// Saves the window's current setup under the entered name.
    pub(super) fn create(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let name = self.new_name.read(cx).value().to_string();
        let result = self
            .workspace
            .update(cx, |ws, cx| bridge::create_from_current(ws, &name, cx));
        match result {
            Ok(Ok(())) => {
                self.error = None;
                self.new_name
                    .update(cx, |input, cx| input.set_value("", window, cx));
            }
            Ok(Err(err)) => self.error = Some(err),
            Err(_) => {}
        }
        cx.notify();
    }

    pub(super) fn switch(
        &mut self,
        id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.confirm_remove = None;
        let _ = self.workspace.update(cx, |ws, cx| {
            bridge::switch(ws, id, window, cx);
        });
        cx.notify();
    }

    pub(super) fn update_from_current(&mut self, id: &str, cx: &mut Context<'_, Self>) {
        self.confirm_remove = None;
        let _ = self
            .workspace
            .update(cx, |ws, cx| bridge::update_from_current(ws, id, cx));
        cx.notify();
    }

    /// Removes profile `id` on the second click.
    pub(super) fn remove(&mut self, id: &str, cx: &mut Context<'_, Self>) {
        if self.confirm_remove.as_deref() != Some(id) {
            self.confirm_remove = Some(id.to_owned());
            cx.notify();
            return;
        }
        self.confirm_remove = None;
        if self.rename.as_ref().is_some_and(|form| form.id == id) {
            self.rename = None;
        }
        let _ = self
            .workspace
            .update(cx, |ws, cx| bridge::remove(ws, id, cx));
        cx.notify();
    }

    pub(super) fn start_rename(
        &mut self,
        profile: &WorkspaceProfile,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.confirm_remove = None;
        self.error = None;
        let name = profile.name.clone();
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).localized_placeholder(
                || tr!("app.editor.profile_name"),
                window,
                cx,
            );
            state.set_value(name, window, cx);
            state
        });
        input.update(cx, |state, cx| state.focus(window, cx));
        let subscription = cx.subscribe_in(
            &input,
            window,
            |editor, _, event: &InputEvent, _window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => editor.finish_rename(cx),
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        self.rename = Some(RenameForm {
            id: profile.id.clone(),
            input,
            _subscription: subscription,
        });
        cx.notify();
    }

    pub(super) fn finish_rename(&mut self, cx: &mut Context<'_, Self>) {
        let Some(form) = &self.rename else {
            return;
        };
        let name = form.input.read(cx).value().to_string();
        let id = form.id.clone();
        match bridge::rename(&id, &name, cx) {
            Ok(()) => {
                self.rename = None;
                self.error = None;
            }
            Err(err) => self.error = Some(err),
        }
        cx.notify();
    }

    pub(super) fn cancel_rename(&mut self, cx: &mut Context<'_, Self>) {
        self.rename = None;
        self.error = None;
        cx.notify();
    }
}
