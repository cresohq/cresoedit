//! Pilot settings form state (per project), its actions, and the view's navigation helpers.
//! The form is drawn in `settings_render`.

use creso_agents::ProviderId;
use creso_git::GitRepo;
use creso_pilot::{EnvVar, PilotProvider, PilotSettings, provider_block_reason};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::{App, AppContext as _, Context, Entity, Subscription, Window};

use super::ModelCatalog;
use super::choices::base_branch_choices;
use super::settings_providers::MAX_PRIORITY;
use super::settings_templates::TemplateFormState;
use super::view::PilotView;
use crate::WindowAction;
use crate::automation;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

/// Editable copy of the settings while the form is open.
pub(crate) struct SettingsForm {
    pub(super) page: super::settings_render::SettingsPage,
    original: PilotSettings,
    pub(super) draft: PilotSettings,
    pub(super) env: Entity<TextareaState>,
    /// Base branch choices, loaded in the background when the form opens (`None` = loading).
    pub(super) branches: Option<Vec<String>>,
    /// Template select state.
    pub(super) template: TemplateFormState,
    /// Keeps `draft.env` in step with the variables field (for the template's "modified" state).
    _env_change: Subscription,
}

fn merge_form(mut live: PilotSettings, old: &PilotSettings, draft: PilotSettings) -> PilotSettings {
    if draft.pickup_label != old.pickup_label {
        live.pickup_label = draft.pickup_label;
    }
    if draft.base_branch != old.base_branch {
        live.base_branch = draft.base_branch;
    }
    if draft.finish != old.finish {
        live.finish = draft.finish;
    }
    if draft.merged_remote_branch != old.merged_remote_branch {
        live.merged_remote_branch = draft.merged_remote_branch;
    }
    if draft.providers != old.providers {
        live.providers = draft.providers;
    }
    if draft.retry_minutes != old.retry_minutes {
        live.retry_minutes = draft.retry_minutes;
    }
    // The variables and the template they came from are saved together.
    if draft.env != old.env || draft.template != old.template {
        live.env = draft.env;
        live.template = draft.template;
    }
    if draft.max_parallel != old.max_parallel {
        live.max_parallel = draft.max_parallel;
    }
    if draft.checks_one_at_a_time != old.checks_one_at_a_time {
        live.checks_one_at_a_time = draft.checks_one_at_a_time;
    }
    if draft.notifications != old.notifications {
        live.notifications = draft.notifications;
    }
    if old.full_auto_confirmed && !draft.full_auto_confirmed {
        live.full_auto_confirmed = false;
    }
    live
}

#[test]
fn stale_form_cannot_grant_consent() {
    let old = PilotSettings {
        full_auto_confirmed: true,
        ..PilotSettings::default()
    };
    let live = PilotSettings {
        retry_minutes: 42,
        ..PilotSettings::default()
    };
    let mut draft = old.clone();
    draft.notifications = !old.notifications;
    let saved = merge_form(live, &old, draft);
    assert!(!saved.full_auto_confirmed);
    assert_eq!(saved.retry_minutes, 42);
    assert_ne!(saved.notifications, old.notifications);
}

impl SettingsForm {
    fn new(settings: PilotSettings, window: &mut Window, cx: &mut Context<'_, PilotView>) -> Self {
        let env = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder("CARGO_TARGET_DIR={project}/target/pilot-{slot}")
        });
        env.update(cx, |s, cx| {
            s.set_value(EnvVar::format_lines(&settings.env), window, cx);
        });
        let env_change = cx.subscribe_in(&env, window, |view, env, event: &InputEvent, _, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let vars = EnvVar::parse_lines(&env.read(cx).value());
            // Redraw only when the variables changed, not on every keystroke.
            if let Some(form) = view.form.as_mut()
                && form.draft.env != vars
            {
                form.draft.env = vars;
                cx.notify();
            }
        });
        Self {
            page: super::settings_render::SettingsPage::Providers,
            original: settings.clone(),
            draft: settings,
            env,
            branches: None,
            template: TemplateFormState::new(cx),
            _env_change: env_change,
        }
    }

    /// Settings with the inputs applied.
    fn collect(&self, cx: &App) -> PilotSettings {
        let mut settings = self.draft.clone();
        settings.pickup_label = settings.pickup_label.trim().to_owned();
        settings.env = EnvVar::parse_lines(&self.env.read(cx).value());
        settings
    }
}

/// Why `provider` cannot be added, if it cannot.
pub(crate) fn block_reason(provider: ProviderId, cx: &App) -> Option<&'static str> {
    let enabled = cx
        .try_global::<SharedAgentProfiles>()
        .is_some_and(|p| p.config.is_provider_enabled(provider));
    let installed = automation::host(cx).is_some_and(|host| host.is_installed(provider, cx));
    provider_block_reason(enabled, installed)
}

impl PilotView {
    pub(super) fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.close_label_picker(cx);
        if self.form.take().is_none() {
            let Some(settings) = self.pilot.read(cx).settings.clone() else {
                return;
            };
            for entry in &settings.providers {
                ModelCatalog::ensure(entry.provider, cx);
            }
            self.form = Some(SettingsForm::new(settings, window, cx));
            self.load_branches(cx);
        }
        cx.notify();
    }

    /// Lists the repository's branches for the base branch menu (off the UI thread).
    fn load_branches(&self, cx: &Context<'_, Self>) {
        let project = self.pilot.read(cx).project.clone();
        let task = cx.background_executor().spawn(async move {
            GitRepo::discover(&project)
                .and_then(|repo| repo.branches())
                .map_or_else(|_| Vec::new(), |branches| base_branch_choices(&branches))
        });
        cx.spawn(async move |view, cx| {
            let branches = task.await;
            let _ = view.update(cx, |view, cx| {
                if let Some(form) = view.form.as_mut() {
                    form.branches = Some(branches);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn save_form(&mut self, cx: &mut Context<'_, Self>) {
        let Some(form) = self.form.take() else {
            return;
        };
        self.close_label_picker(cx);
        let settings = form.collect(cx);
        self.pilot.update(cx, |pilot, cx| {
            let Some(current) = pilot.settings.clone() else {
                return;
            };
            let settings = merge_form(current, &form.original, settings);
            let label_changed = pilot
                .settings
                .as_ref()
                .is_some_and(|old| old.pickup_label() != settings.pickup_label());
            pilot.save_settings(settings, cx);
            // The queue lists the new label's issues right away.
            if label_changed {
                pilot.refresh_queue(cx);
            }
        });
        cx.notify();
    }

    pub(super) fn edit_draft(
        &mut self,
        edit: impl FnOnce(&mut SettingsForm),
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(form) = self.form.as_mut() {
            edit(form);
            cx.notify();
        }
    }

    pub(super) fn add_provider(&mut self, provider: ProviderId, cx: &mut Context<'_, Self>) {
        ModelCatalog::ensure(provider, cx);
        self.edit_draft(
            |form| {
                // A new entry is a fallback: one below the lowest priority in the list.
                let priority = form.draft.next_priority().min(MAX_PRIORITY);
                form.draft.providers.push(PilotProvider {
                    priority,
                    ..PilotProvider::new(provider)
                });
            },
            cx,
        );
    }

    /// Moves an entry within its priority group (the list stays sorted by priority).
    pub(super) fn move_provider(&mut self, index: usize, up: bool, cx: &mut Context<'_, Self>) {
        self.edit_draft(
            |form| {
                form.draft.move_provider(index, up);
            },
            cx,
        );
    }

    pub(super) fn remove_provider(&mut self, index: usize, cx: &mut Context<'_, Self>) {
        self.edit_draft(
            |form| {
                if index < form.draft.providers.len() {
                    form.draft.providers.remove(index);
                }
            },
            cx,
        );
    }

    /// Opens `workflow.md` in the editor, creating it from the built-in default first.
    pub(super) fn edit_workflow(&self, window: &Window, cx: &Context<'_, Self>) {
        let store = self.pilot.read(cx).store.clone();
        let pilot = self.pilot.downgrade();
        let host = self.host.clone();
        let task = cx.background_executor().spawn(async move {
            let path = store.ensure_workflow_file();
            (path, store.load_workflow())
        });
        cx.spawn_in(window, async move |_, cx| {
            let (path, workflow) = task.await;
            let _ = pilot.update(cx, |pilot, cx| {
                pilot.workflow = workflow.ok().flatten();
                pilot.changed(cx);
            });
            match path {
                Ok(path) => {
                    let _ = cx.update(|window, cx| {
                        host.dispatch(WindowAction::OpenFile(path), window, cx);
                    });
                }
                Err(err) => {
                    let _ = pilot.update(cx, |pilot, cx| {
                        pilot.error = Some(err.to_string());
                        pilot.changed(cx);
                    });
                }
            }
        })
        .detach();
    }

    /// Goes back to the built-in workflow (removes `workflow.md`).
    pub(super) fn reset_workflow(&self, cx: &Context<'_, Self>) {
        let store = self.pilot.read(cx).store.clone();
        let pilot = self.pilot.downgrade();
        let task = cx
            .background_executor()
            .spawn(async move { store.reset_workflow() });
        cx.spawn(async move |_, cx| {
            let result = task.await;
            let _ = pilot.update(cx, |pilot, cx| {
                match result {
                    Ok(()) => pilot.workflow = None,
                    Err(err) => pilot.error = Some(err.to_string()),
                }
                pilot.changed(cx);
            });
        })
        .detach();
    }

    /// Opens the run's chat in the fullscreen workspace.
    pub(super) fn open_chat(&self, chat_id: &str, window: &mut Window, cx: &mut Context<'_, Self>) {
        let project = self.pilot.read(cx).project.clone();
        let local_id =
            automation::host(cx).and_then(|host| host.active_chat(&project, chat_id, cx));
        if let Some(local_id) = local_id {
            self.host
                .dispatch(WindowAction::ShowChat(local_id), window, cx);
        }
    }

    /// Opens the manual test list in the editor (created first if missing).
    pub(super) fn open_manual_tests(&self, window: &Window, cx: &Context<'_, Self>) {
        let pilot = self.pilot.read(cx);
        let store = pilot.store.clone();
        let list = pilot.manual_tests.clone();
        let path = store.manual_tests_path();
        let host = self.host.clone();
        let task = cx.background_executor().spawn(async move {
            #[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
            let exists = path.exists();
            if !exists {
                let _ = store.save_manual_tests(&list);
            }
            path
        });
        cx.spawn_in(window, async move |_, cx| {
            let path = task.await;
            let _ = cx.update(|window, cx| {
                host.dispatch(WindowAction::OpenFile(path), window, cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use creso_pilot::PilotSettings;

    #[test]
    fn workflow_is_not_part_of_the_settings_file() -> Result<(), serde_json::Error> {
        // The prompt lives in `workflow.md`; old settings files with the field still load.
        let settings: PilotSettings =
            serde_json::from_str(r#"{"workflow_prompt":"old","retry_minutes":3}"#)?;
        assert_eq!(settings.retry_minutes, 3);
        Ok(())
    }
}
