//! The "Routines" view of the fullscreen AI workspace: the list of a project's routines, the
//! create/edit form, and the one-time full-auto warning (shared with Creso Pilot).

#[cfg(test)]
mod tests;

use creso_core::clock::unix_secs_signed;
use creso_ui_agents::chats;
use creso_ui_shared::render_span;
use std::collections::HashSet;
use std::path::PathBuf;

use creso_kit::{
    App, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    Window, div,
};
use creso_pilot::PilotProvider;
use creso_pilot::routine::next_run::local_date;
use creso_pilot::routine::{Routine, new_routine_id};
use creso_remote::routine_version;
use jiff::tz::TimeZone;

use super::RoutineProject;
use super::form::RoutineForm;
use super::form_fields::{Conflict, conflict};
use super::form_host::FormHost;
use super::form_render::render_form;
use crate::automation;
use crate::pilot::PilotHub;
use crate::{WindowAction, WindowActions};
use creso_core::canonicalize_project_path;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

pub struct RoutinesView {
    pub(super) project: Entity<RoutineProject>,
    host: WindowActions,
    pub(super) form: Option<RoutineForm>,
    /// Why the chat of a run could not be opened.
    pub(super) chat_error: Option<String>,
    /// The full-auto warning is open (before the project's first routine is saved).
    pub(super) confirming: bool,
    /// Routine whose delete waits for confirmation.
    pub(super) confirm_delete: Option<String>,
    /// Routines whose run history is shown.
    pub(super) expanded: HashSet<String>,
    /// Times use a 12-hour clock (read when the view opens, not in `render`).
    pub(super) twelve_hour: bool,
    _observe: Subscription,
}

impl std::fmt::Debug for RoutinesView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoutinesView")
            .field("project", &self.project)
            .finish_non_exhaustive()
    }
}

impl RoutinesView {
    pub fn new(
        project: Entity<RoutineProject>,
        host: WindowActions,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let observe = cx.observe(&project, |_, _, cx| cx.notify());
        Self {
            project,
            host,
            form: None,
            chat_error: None,
            confirming: false,
            confirm_delete: None,
            expanded: HashSet::new(),
            twelve_hour: false,
            _observe: observe,
        }
    }

    pub const fn project(&self) -> &Entity<RoutineProject> {
        &self.project
    }

    /// Called when the view is shown: reads the clock format and loads the project's Pilot
    /// settings (full-auto confirmation, provider fallback list).
    pub fn opened(&mut self, twelve_hour: bool, cx: &mut Context<'_, Self>) {
        self.twelve_hour = twelve_hour;
        let project = self.project.read(cx).project.clone();
        let pilot = PilotHub::project(&project, cx);
        pilot.update(cx, |pilot, cx| pilot.ensure_loaded(cx));
        cx.notify();
    }

    pub(super) fn open_form(
        &mut self,
        id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let existing = id.and_then(|id| self.project.read(cx).routine(id).cloned());
        let provider = existing.as_ref().map_or_else(
            || default_provider(&self.project.read(cx).project, cx),
            |r| r.provider.clone(),
        );
        chats::load_models(provider.provider, cx);
        let Some(today) = local_date(unix_secs_signed(), &TimeZone::system()) else {
            tracing::warn!("routines: the system clock is outside the supported date range");
            return;
        };
        self.form = Some(RoutineForm::new(
            existing.as_ref(),
            provider,
            today,
            window,
            cx,
        ));
        cx.notify();
    }

    /// Whether the project's full-auto warning was confirmed (shared with Creso Pilot);
    /// `None` while the Pilot settings load.
    fn full_auto_confirmed(&self, cx: &creso_kit::App) -> Option<bool> {
        let project = &self.project.read(cx).project;
        let pilot = PilotHub::get(project, cx)?;
        pilot
            .read(cx)
            .settings
            .as_ref()
            .map(|s| s.full_auto_confirmed)
    }

    /// Why the edited routine cannot be saved yet: it was changed or deleted elsewhere (on a
    /// phone, by an agent) while the form was open. Saving again then does what the user wants.
    fn changed_elsewhere(&mut self, cx: &creso_kit::App) -> Option<String> {
        let form = self.form.as_mut()?;
        let id = form.editing.as_deref()?;
        let current = self.project.read(cx).routine(id).map(routine_version);
        let message = match conflict(form.version.as_deref(), current.as_deref())? {
            Conflict::Changed => tr!("routines.routines.changed_elsewhere"),
            Conflict::Deleted => {
                form.editing = None;
                tr!("routines.routines.deleted_elsewhere")
            }
        };
        form.version = current;
        Some(String::from(message))
    }

    /// "I understand" in the full-auto warning: remembers it for the project, then saves.
    pub(super) fn confirm_full_auto(&mut self, cx: &mut Context<'_, Self>) {
        let project = self.project.read(cx).project.clone();
        let pilot = PilotHub::project(&project, cx);
        if pilot.read(cx).settings.is_none() {
            if let Some(form) = self.form.as_mut() {
                form.error = Some(String::from(tr!(
                    "routines.routines.the_projects_settings_are_still"
                )));
            }
            self.confirming = false;
            cx.notify();
            return;
        }
        pilot.update(cx, |pilot, cx| {
            pilot.update_settings(|s| s.full_auto_confirmed = true, cx);
        });
        self.confirming = false;
        self.commit_form(cx);
    }

    fn commit_form(&mut self, cx: &mut Context<'_, Self>) {
        let Some(form) = self.form.as_ref() else {
            return;
        };
        let result = match form.collect(cx) {
            Ok(result) => result,
            Err(err) => {
                if let Some(form) = self.form.as_mut() {
                    form.error = Some(err);
                }
                cx.notify();
                return;
            }
        };
        let editing = form.editing.clone();
        let now = unix_secs_signed();
        self.project.update(cx, |project, cx| {
            let id = editing.unwrap_or_else(|| {
                let ids = project.routines.iter().flatten().map(|r| r.id.as_str());
                new_routine_id(creso_core::clock::unix_millis().into(), ids)
            });
            project.upsert(
                Routine {
                    id,
                    name: result.name,
                    prompt: result.prompt,
                    schedule: result.schedule,
                    provider: result.provider,
                    folder: result.folder,
                    catch_up: result.catch_up,
                    paused: false,
                    created_at: now,
                    done_until: now,
                    scheduled_runs: 0,
                    history: Vec::new(),
                },
                cx,
            );
        });
        self.form = None;
        cx.notify();
    }

    /// Opens a run's chat in the fullscreen workspace (restored first when it was archived).
    pub(super) fn open_chat(
        &mut self,
        chat_id: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let project = self.project.read(cx).project.clone();
        if show_chat(&self.host, &project, chat_id, window, cx) {
            return;
        }
        let Some(automation) =
            automation::host(cx).filter(|host| host.is_archived_chat(&project, chat_id, cx))
        else {
            return;
        };
        if self.chat_error.take().is_some() {
            cx.notify();
        }
        let host = self.host.clone();
        let view = cx.weak_entity();
        let handle = window.window_handle();
        let wanted = chat_id.to_owned();
        let target = project.clone();
        automation.restore_chat(
            &project,
            chat_id,
            Box::new(move |result, cx| {
                if let Err(err) = result {
                    let message = tr!("routines.view.could_not_open_the_chat", err = err.text());
                    let _ = view.update(cx, |view, cx| {
                        view.chat_error = Some(message);
                        cx.notify();
                    });
                    return;
                }
                let _ = handle.update(cx, |_, window, cx| {
                    show_chat(&host, &target, &wanted, window, cx);
                });
            }),
            cx,
        );
    }
}

/// Provider, account, and model of a new chat in `project` (the current defaults).
pub(super) fn default_provider(project: &std::path::Path, cx: &creso_kit::App) -> PilotProvider {
    let project = canonicalize_project_path(project);
    let Some(profiles) = cx.try_global::<SharedAgentProfiles>() else {
        return PilotProvider::new(creso_agents::ProviderId::Claude);
    };
    let config = &profiles.config;
    let provider = config.default_provider;
    PilotProvider {
        provider,
        profile_id: config.active_profile(provider).map(|p| p.id.clone()),
        model: config
            .preferred_model_for_workspace(&project, provider)
            .map(ToOwned::to_owned),
        thinking: None,
        priority: 0,
    }
}

/// Shows the active chat `chat_id`; `false` when it is not active.
fn show_chat(
    host: &WindowActions,
    project: &std::path::Path,
    chat_id: &str,
    window: &mut Window,
    cx: &mut creso_kit::App,
) -> bool {
    if !automation::host(cx).is_some_and(|host| host.is_open_chat(project, chat_id, cx)) {
        return false;
    }
    host.dispatch(WindowAction::ShowChat(chat_id.to_owned()), window, cx);
    true
}

impl FormHost for RoutinesView {
    fn project_path(&self, cx: &App) -> PathBuf {
        self.project.read(cx).project.clone()
    }

    fn twelve_hour(&self) -> bool {
        self.twelve_hour
    }

    fn clock_name(&self, _: &App) -> SharedString {
        SharedString::from(tr!("routines.routines.local_time"))
    }

    fn form_mut(&mut self) -> Option<&mut RoutineForm> {
        self.form.as_mut()
    }

    /// Save: checks the form; a new routine asks for the full-auto confirmation first.
    fn save_form(&mut self, _: &Window, cx: &mut Context<'_, Self>) {
        let Some(form) = self.form.as_mut() else {
            return;
        };
        if let Err(err) = form.collect(cx) {
            form.error = Some(err);
            cx.notify();
            return;
        }
        if let Some(message) = self.changed_elsewhere(cx) {
            if let Some(form) = self.form.as_mut() {
                form.error = Some(message);
            }
            cx.notify();
            return;
        }
        let Some(form) = self.form.as_ref() else {
            return;
        };
        let creating = form.editing.is_none();
        if creating && self.full_auto_confirmed(cx) != Some(true) {
            self.confirming = true;
            cx.notify();
            return;
        }
        self.commit_form(cx);
    }

    fn close_form(&mut self, cx: &mut Context<'_, Self>) {
        self.form = None;
        self.confirming = false;
        cx.notify();
    }
}

impl Render for RoutinesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("RoutinesView");
        let body = self
            .form
            .as_ref()
            .map_or_else(|| self.render_list(cx), |form| render_form(self, form, cx));
        let mut root = div().relative().flex().flex_col().size_full().child(body);
        if self.confirming {
            root = root.child(Self::render_confirm(cx));
        }
        root
    }
}
