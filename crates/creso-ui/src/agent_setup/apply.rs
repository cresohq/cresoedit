//! Carries out the rows the user checked. Config, account, and in-memory Pilot and routine
//! changes apply on the UI thread; snippet and task files, and Pilot settings or routines that
//! are not loaded, are written on the background executor; extensions go through the store.
//!
//! Every change succeeds or fails on its own; the result per row goes back to the agent.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use creso_agents::AgentProfilesConfig;
use creso_agents::creso_mcp::setup::ExtensionAction;
use creso_core::snippets::user_snippets_dir;
use creso_pilot::routine::Routine;
use creso_pilot::{PilotSettings, PilotStore};
use gpui_kit::{Context, Task, Window};
use serde_json::Value;

use super::edits::{apply_config, apply_profile, apply_snippet, apply_task};
use super::plan::{Edit, SnippetEdit, TaskEdit};
use crate::pilot::PilotHub;
use crate::routines::RoutinesHub;
use crate::workspace::CresoWorkspace;
use crate::workspace::extensions::agent_extensions::{
    AgentExtensionResults, AgentExtensionStep, run_agent_extension_steps,
};

type Results = BTreeMap<usize, Result<(), String>>;

/// File work for the background executor.
#[derive(Default)]
struct DiskWork {
    project_root: PathBuf,
    snippets: Vec<(usize, SnippetEdit)>,
    tasks: Vec<(usize, TaskEdit)>,
    /// Pilot settings to change on disk (they are not loaded in this window).
    pilot: Vec<(usize, String, Value)>,
    routines: Vec<(usize, Routine)>,
}

/// Applies `edits` (row index, edit); resolves to the result of every row.
pub(super) fn apply(
    ws: &mut CresoWorkspace,
    edits: Vec<(usize, Edit)>,
    project_root: PathBuf,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> Task<Results> {
    let mut results = Results::new();
    let mut disk = DiskWork {
        project_root,
        ..DiskWork::default()
    };
    let mut config = ws.config.clone();
    let mut config_changed = false;
    let mut profiles = ws.agent_state(cx).profiles.clone();
    let mut profiles_changed = false;
    let mut pilot = Vec::new();
    let mut routines = Vec::new();
    let mut extensions = Vec::new();
    let mut removed: Vec<(usize, String)> = Vec::new();
    for (row, edit) in edits {
        match edit {
            Edit::Config(edit) => {
                let mut next = config.clone();
                let result = apply_config(&mut next, &edit);
                if result.is_ok() {
                    config = next;
                    config_changed = true;
                }
                results.insert(row, result);
            }
            Edit::Profile(edit) => {
                let mut next = profiles.clone();
                let root = AgentProfilesConfig::default_profiles_root();
                let result = apply_profile(&mut next, &edit, &root);
                if result.is_ok() {
                    profiles = next;
                    profiles_changed = true;
                }
                results.insert(row, result);
            }
            Edit::Extension { id, action } => {
                if action == ExtensionAction::Uninstall {
                    removed.push((row, id.clone()));
                }
                extensions.push(AgentExtensionStep { row, id, action });
            }
            Edit::Snippet(edit) => disk.snippets.push((row, edit)),
            Edit::Task(edit) => disk.tasks.push((row, edit)),
            Edit::Pilot { key, value } => pilot.push((row, key, value)),
            Edit::Routine(routine) => routines.push((row, *routine)),
        }
    }
    if config_changed {
        ws.apply_config_live(config, window, cx);
    }
    if profiles_changed {
        ws.update_agent_state(cx, |agents| agents.profiles = profiles);
        ws.persist_agent_profiles_async(cx);
    }
    let project = disk.project_root.clone();
    disk.pilot = apply_pilot_live(&project, pilot, &mut results, cx);
    disk.routines = apply_routines_live(&project, routines, &mut results, cx);
    let extension_rows: Vec<usize> = extensions.iter().map(|step| step.row).collect();
    let extension_results = start_extensions(ws, extensions, &mut results, window, cx);
    let reload_snippets = !disk.snippets.is_empty();
    let reload_tasks = !disk.tasks.is_empty();
    let disk_task = cx
        .background_executor()
        .spawn(async move { write_disk(disk) });
    cx.spawn_in(window, async move |this, cx| {
        results.extend(disk_task.await);
        if let Some(receiver) = extension_results {
            match receiver.recv().await {
                Ok(done) => results.extend(done),
                Err(_) => {
                    for row in extension_rows {
                        results.insert(row, Err(String::from("The extension change did not run.")));
                    }
                }
            }
        }
        let _ = this.update(cx, |ws, cx| {
            forget_removed_settings(ws, &removed, &results, cx);
            if reload_snippets {
                ws.explorer.snippets.borrow_mut().invalidate();
            }
            if reload_tasks {
                crate::tasks::reload_project_tasks(ws, cx);
            }
        });
        results
    })
}

/// Starts the extension steps as one store change; a busy store fails all of them at once.
fn start_extensions(
    ws: &mut CresoWorkspace,
    steps: Vec<AgentExtensionStep>,
    results: &mut Results,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> Option<async_channel::Receiver<AgentExtensionResults>> {
    if steps.is_empty() {
        return None;
    }
    let rows: Vec<usize> = steps.iter().map(|step| step.row).collect();
    match run_agent_extension_steps(ws, steps, window, cx) {
        Ok(receiver) => Some(receiver),
        Err(error) => {
            for row in rows {
                results.insert(row, Err(error.clone()));
            }
            None
        }
    }
}

/// As when removing an extension in Settings, its stored settings go once the removal worked.
fn forget_removed_settings(
    ws: &mut CresoWorkspace,
    removed: &[(usize, String)],
    results: &Results,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let mut changed = false;
    for (row, id) in removed {
        if matches!(results.get(row), Some(Ok(()))) {
            ws.config.extension_settings.remove_extension(id);
            changed = true;
        }
    }
    if changed {
        ws.persist_config_async(cx);
    }
}

/// Pilot changes for a loaded Pilot apply in memory (it saves them); the rest is returned for
/// the disk.
fn apply_pilot_live(
    project: &Path,
    changes: Vec<(usize, String, Value)>,
    results: &mut Results,
    cx: &mut Context<'_, CresoWorkspace>,
) -> Vec<(usize, String, Value)> {
    if changes.is_empty() {
        return changes;
    }
    let live = PilotHub::get(project, cx).filter(|pilot| pilot.read(cx).settings().is_some());
    let Some(pilot) = live else {
        return changes;
    };
    let mut settings = pilot.read(cx).settings().cloned().unwrap_or_default();
    for (row, key, value) in changes {
        let result = creso_pilot::agent_settings::change(&settings, &key, &value);
        results.insert(row, result.map(|next| settings = next));
    }
    pilot.update(cx, |pilot, cx| pilot.apply_agent_settings(settings, cx));
    Vec::new()
}

/// Routines of a loaded project apply in memory (it saves them); the rest is returned for the
/// disk.
fn apply_routines_live(
    project: &Path,
    routines: Vec<(usize, Routine)>,
    results: &mut Results,
    cx: &mut Context<'_, CresoWorkspace>,
) -> Vec<(usize, Routine)> {
    if routines.is_empty() {
        return routines;
    }
    let live = RoutinesHub::get(project, cx).filter(|hub| hub.read(cx).loaded_routines().is_some());
    let Some(hub) = live else {
        return routines;
    };
    for (row, routine) in routines {
        let applied = hub.update(cx, |hub, cx| hub.apply_agent_routine(routine, cx));
        let result = if applied {
            Ok(())
        } else {
            Err(String::from("The routines are not loaded."))
        };
        results.insert(row, result);
    }
    Vec::new()
}

#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn write_disk(work: DiskWork) -> Results {
    let mut results = Results::new();
    let snippets_dir = user_snippets_dir();
    for (row, edit) in work.snippets {
        let path = snippets_dir.join(format!("{}.json", edit.language));
        let result = match std::fs::read_to_string(&path) {
            Ok(text) => Ok(Some(text)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(format!("Could not read {}: {err}", path.display())),
        }
        .and_then(|current| apply_snippet(current.as_deref(), &edit))
        .and_then(|text| {
            std::fs::create_dir_all(&snippets_dir)
                .map_err(|err| err.to_string())
                .and_then(|()| {
                    creso_core::atomic_write(&path, text.as_bytes()).map_err(|err| err.to_string())
                })
        });
        results.insert(row, result);
    }
    if !work.tasks.is_empty() {
        let root = &work.project_root;
        match creso_projects::tasks::load_tasks(root) {
            Ok(mut tasks) => {
                for (row, edit) in work.tasks {
                    let result = apply_task(&tasks, &edit).and_then(|next| {
                        creso_projects::tasks::save_tasks(root, &next)
                            .map_err(|err| err.to_string())
                            .map(|()| tasks = next)
                    });
                    results.insert(row, result);
                }
            }
            Err(err) => {
                for (row, _) in work.tasks {
                    results.insert(row, Err(format!("Could not read the tasks: {err}")));
                }
            }
        }
    }
    let canonical = std::fs::canonicalize(&work.project_root).unwrap_or(work.project_root);
    let store = PilotStore::for_project(&canonical);
    if !work.pilot.is_empty() {
        write_pilot(&store, work.pilot, &mut results);
    }
    if !work.routines.is_empty() {
        write_routines(&store, work.routines, &mut results);
    }
    results
}

fn write_pilot(store: &PilotStore, changes: Vec<(usize, String, Value)>, results: &mut Results) {
    let mut settings: PilotSettings = match store.load_settings() {
        Ok(saved) => saved.unwrap_or_default(),
        Err(err) => {
            for (row, ..) in changes {
                results.insert(
                    row,
                    Err(format!("Could not read the Pilot settings: {err}")),
                );
            }
            return;
        }
    };
    let mut rows = Vec::new();
    for (row, key, value) in changes {
        match creso_pilot::agent_settings::change(&settings, &key, &value) {
            Ok(next) => {
                settings = next;
                rows.push(row);
            }
            Err(error) => {
                results.insert(row, Err(error));
            }
        }
    }
    let saved = store
        .save_settings(&settings)
        .map_err(|err| err.to_string());
    for row in rows {
        results.insert(row, saved.clone());
    }
}

fn write_routines(store: &PilotStore, changes: Vec<(usize, Routine)>, results: &mut Results) {
    let mut routines = match store.load_routines() {
        Ok(routines) => routines,
        Err(err) => {
            for (row, _) in changes {
                results.insert(row, Err(format!("Could not read the routines: {err}")));
            }
            return;
        }
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        });
    let rows: Vec<usize> = changes.iter().map(|(row, _)| *row).collect();
    for (_, mut routine) in changes {
        routine.reschedule_from(now);
        if let Some(existing) = routines.iter_mut().find(|known| known.id == routine.id) {
            routine.history = std::mem::take(&mut existing.history);
            routine.scheduled_runs = existing.scheduled_runs;
            routine.created_at = existing.created_at;
            routine.paused = existing.paused;
            *existing = routine;
        } else {
            routines.push(routine);
        }
    }
    let saved = store
        .save_routines(&routines)
        .map_err(|err| err.to_string());
    for row in rows {
        results.insert(row, saved.clone());
    }
}
