//! The editor behind Settings → Creso Pilot: one project's Pilot settings as a draft that is
//! written on Save. The form is drawn in `settings_render`.

use creso_agents::ProviderId;
use creso_git::GitRepo;
use creso_kit::component::input::{InputEvent, TextareaState};
use creso_kit::{App, AppContext as _, Context, Entity, Subscription, Window};
use creso_pilot::{EnvVar, PilotProvider, PilotSettings, provider_block_reason};
use creso_ui_agents::editor::AppChats as _;

use super::choices::base_branch_choices;
use super::label_picker::{LabelMenu, LabelPicked};
use super::settings_draft::{UnsavedSettings, merge_draft};
use super::settings_pages::PilotSettingsPage;
use super::settings_providers::MAX_PRIORITY;
use super::settings_templates::TemplateFormState;
use super::{ModelCatalog, PilotProject};
use crate::automation;
use crate::{WindowAction, WindowActions};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

/// Edits one project's Pilot settings; never starts the Pilot or loads its queue.
///
/// Created when the Settings page opens and dropped with the Settings window, which leaves
/// unsaved edits with the project for the next time.
pub struct PilotSettingsEditor {
    pub(super) pilot: Entity<PilotProject>,
    pub(super) host: WindowActions,
    pub(super) page: PilotSettingsPage,
    /// `None` until the project's settings are loaded.
    pub(super) form: Option<SettingsForm>,
    /// The pickup label picker.
    pub(super) labels: Entity<LabelMenu>,
    /// Base branch choices, loaded in the background (`None` = loading).
    pub(super) branches: Option<Vec<String>>,
    _subscriptions: [Subscription; 4],
}

impl std::fmt::Debug for PilotSettingsEditor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PilotSettingsEditor")
            .field("pilot", &self.pilot)
            .field("page", &self.page)
            .finish_non_exhaustive()
    }
}

/// Editable copy of the settings.
pub(super) struct SettingsForm {
    /// The settings the draft started from.
    original: PilotSettings,
    pub(super) draft: PilotSettings,
    pub(super) env: Entity<TextareaState>,
    /// Template select state.
    pub(super) template: TemplateFormState,
    /// Keeps `draft.env` in step with the variables field (for the template's "modified" state).
    _env_change: Subscription,
}

impl SettingsForm {
    fn new(
        original: PilotSettings,
        draft: PilotSettings,
        window: &mut Window,
        cx: &mut Context<'_, PilotSettingsEditor>,
    ) -> Self {
        let env = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder("CARGO_TARGET_DIR={project}/target/pilot-{slot}")
        });
        env.update(cx, |s, cx| {
            s.set_value(EnvVar::format_lines(&draft.env), window, cx);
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
            original,
            draft,
            env,
            template: TemplateFormState::new(cx),
            _env_change: env_change,
        }
    }

    /// `true` while the draft has edits that are not saved.
    pub(super) fn is_dirty(&self) -> bool {
        self.draft != self.original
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

impl PilotSettingsEditor {
    pub fn new(
        pilot: Entity<PilotProject>,
        host: WindowActions,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let labels = cx.new(|cx| LabelMenu::new(pilot.clone(), cx));
        let subscriptions = [
            cx.observe_in(&pilot, window, |editor, _, window, cx| {
                editor.sync(window, cx);
                cx.notify();
            }),
            cx.observe(&labels, |_, _, cx| cx.notify()),
            cx.subscribe(&labels, |editor, _, picked: &LabelPicked, cx| {
                let label = picked.0.clone();
                editor.edit_draft(|form| form.draft.pickup_label = label, cx);
            }),
            cx.on_release(|editor, cx| {
                let unsaved = editor.form.take().filter(SettingsForm::is_dirty);
                if let Some(form) = unsaved {
                    editor.pilot.update(cx, |pilot, _| {
                        pilot.unsaved_settings = Some(UnsavedSettings {
                            original: form.original,
                            draft: form.draft,
                        });
                    });
                }
            }),
        ];
        if let Some(host) = automation::host(cx) {
            // "Add provider" names the agents that are not installed.
            host.ensure_cli_detection(cx);
        }
        pilot.update(cx, |pilot, cx| pilot.ensure_loaded(cx));
        let mut editor = Self {
            pilot,
            host,
            page: PilotSettingsPage::Providers,
            form: None,
            labels,
            branches: None,
            _subscriptions: subscriptions,
        };
        editor.sync(window, cx);
        editor.load_branches(cx);
        editor
    }

    pub const fn pilot(&self) -> &Entity<PilotProject> {
        &self.pilot
    }

    /// Shows one page of the form.
    pub fn show_page(&mut self, page: PilotSettingsPage, cx: &mut Context<'_, Self>) {
        if self.page != page {
            self.page = page;
            self.labels.update(cx, LabelMenu::close);
            cx.notify();
        }
    }

    /// Follows the project's settings: creates the form once they are loaded, and takes over
    /// fields changed elsewhere (queue header, an agent's proposal) without losing edits.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(live) = self.pilot.read(cx).settings.as_ref() else {
            return;
        };
        if self
            .form
            .as_ref()
            .is_some_and(|form| &form.original == live)
        {
            return;
        }
        let live = live.clone();
        if let Some(form) = self.form.as_mut() {
            let draft = merge_draft(live.clone(), &form.original, form.draft.clone());
            let env = (draft.env != form.draft.env).then(|| EnvVar::format_lines(&draft.env));
            form.original = live;
            form.draft = draft;
            if let Some(text) = env {
                form.env
                    .update(cx, |env, cx| env.set_value(text, window, cx));
            }
            return;
        }
        let unsaved = self
            .pilot
            .update(cx, |pilot, _| pilot.unsaved_settings.take());
        let draft = unsaved.map_or_else(
            || live.clone(),
            |unsaved| merge_draft(live.clone(), &unsaved.original, unsaved.draft),
        );
        for entry in &draft.providers {
            ModelCatalog::ensure(entry.provider, &mut cx.chats());
        }
        self.form = Some(SettingsForm::new(live, draft, window, cx));
    }

    /// Drops the edits.
    pub(super) fn cancel(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.labels.update(cx, LabelMenu::close);
        if let Some(form) = self.form.take() {
            self.form = Some(SettingsForm::new(
                form.original.clone(),
                form.original,
                window,
                cx,
            ));
        }
        cx.notify();
    }

    pub(super) fn save(&mut self, cx: &mut Context<'_, Self>) {
        self.labels.update(cx, LabelMenu::close);
        let Some(form) = self.form.as_mut() else {
            return;
        };
        let draft = form.collect(cx);
        let original = &form.original;
        let saved = self.pilot.update(cx, |pilot, cx| {
            let current = pilot.settings.clone()?;
            let label_changed = current.pickup_label() != draft.pickup_label();
            let settings = merge_draft(current, original, draft);
            pilot.save_settings(settings.clone(), cx);
            // The queue lists the new label's issues right away.
            if label_changed {
                pilot.refresh_queue(cx);
            }
            Some(settings)
        });
        if let Some(saved) = saved {
            form.original = saved.clone();
            form.draft = saved;
        }
        cx.notify();
    }

    /// Lists the repository's branches for the base branch menu (off the UI thread).
    fn load_branches(&self, cx: &Context<'_, Self>) {
        let project = self.pilot.read(cx).project.clone();
        let task = cx.background_executor().spawn(async move {
            GitRepo::discover(&project)
                .and_then(|repo| repo.branches())
                .map_or_else(
                    |err| {
                        tracing::warn!(%err, "Could not list the base branches");
                        Vec::new()
                    },
                    |branches| base_branch_choices(&branches),
                )
        });
        cx.spawn(async move |view, cx| {
            let branches = task.await;
            let _ = view.update(cx, |view, cx| {
                view.branches = Some(branches);
                cx.notify();
            });
        })
        .detach();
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
        ModelCatalog::ensure(provider, &mut cx.chats());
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
                match workflow {
                    Ok(workflow) => pilot.workflow = workflow,
                    Err(err) => pilot.error = Some(err.to_string()),
                }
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
