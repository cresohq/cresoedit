//! Pilot settings form state (per project), its actions, and the view's navigation helpers.
//! The form is drawn in `settings_render`.

use creso_agents::ProviderId;
use creso_git::GitRepo;
use creso_pilot::{EnvVar, PilotProvider, PilotSettings, provider_block_reason};
use gpui_kit::component::input::TextareaState;
use gpui_kit::{App, AppContext as _, Context, Entity, Window};

use super::choices::base_branch_choices;
use super::models::ModelCatalog;
use super::view::PilotView;
use crate::agent_registry::{AgentRegistry, SharedCliState};
use crate::app_state::SharedAgentProfiles;

/// Editable copy of the settings while the form is open.
pub(crate) struct SettingsForm {
    pub(super) draft: PilotSettings,
    pub(super) env: Entity<TextareaState>,
    /// Base branch choices, loaded in the background when the form opens (`None` = loading).
    pub(super) branches: Option<Vec<String>>,
}

impl SettingsForm {
    fn new(settings: PilotSettings, window: &mut Window, cx: &mut App) -> Self {
        let env = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder("CARGO_TARGET_DIR={project}/target")
        });
        env.update(cx, |s, cx| {
            s.set_value(EnvVar::format_lines(&settings.env), window, cx);
        });
        Self {
            draft: settings,
            env,
            branches: None,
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
pub(super) fn block_reason(provider: ProviderId, cx: &App) -> Option<&'static str> {
    let enabled = cx
        .try_global::<SharedAgentProfiles>()
        .is_some_and(|p| p.config.is_provider_enabled(provider));
    let installed = cx
        .try_global::<SharedCliState>()
        .is_some_and(|cli| cli.is_installed(provider));
    provider_block_reason(enabled, installed)
}

impl PilotView {
    pub(super) fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.close_label_picker(cx);
        if self.form.take().is_none() {
            let settings = self.pilot.read(cx).settings.clone().unwrap_or_default();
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
            |form| form.draft.providers.push(PilotProvider::new(provider)),
            cx,
        );
    }

    pub(super) fn move_provider(&mut self, index: usize, up: bool, cx: &mut Context<'_, Self>) {
        self.edit_draft(
            |form| {
                let other = if up {
                    index.checked_sub(1)
                } else {
                    Some(index + 1)
                };
                if let Some(other) = other.filter(|o| *o < form.draft.providers.len())
                    && index < form.draft.providers.len()
                {
                    form.draft.providers.swap(index, other);
                }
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
        let workspace = self.workspace.clone();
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
                    let _ = workspace.update_in(cx, |ws, window, cx| {
                        ws.open_paths_async(vec![path], window, cx);
                        ws.agent_fullscreen_open = false;
                        cx.notify();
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
        let local_id = cx
            .try_global::<AgentRegistry>()
            .and_then(|reg| reg.workspace(&project))
            .and_then(|rt| rt.session_by_chat_id(chat_id))
            .map(|s| s.local_id);
        if let Some(local_id) = local_id {
            let _ = self.workspace.update(cx, |ws, cx| {
                crate::workspace::pull_requests::show_agent_chat(ws, local_id, window, cx);
            });
        }
    }

    /// Opens the manual test list in the editor (created first if missing).
    pub(super) fn open_manual_tests(&self, window: &Window, cx: &Context<'_, Self>) {
        let pilot = self.pilot.read(cx);
        let store = pilot.store.clone();
        let list = pilot.manual_tests.clone();
        let path = store.manual_tests_path();
        let workspace = self.workspace.clone();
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
            let _ = workspace.update_in(cx, |ws, window, cx| {
                ws.open_paths_async(vec![path], window, cx);
                ws.agent_fullscreen_open = false;
                cx.notify();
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
