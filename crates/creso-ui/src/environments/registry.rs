//! App-wide environment state per project, shared by every window of that project.
//!
//! A project's definitions are read once (in the background) when the project opens, and written
//! in the background after every change. Saves of one project never overlap: a change made while a
//! save is running is written right after it, so the newest state always lands last.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use creso_chats_client::protocol::Env;
use creso_kit::{App, BorrowAppContext as _, Global};
use creso_projects::environments::{
    EnvironmentError, EnvironmentSet, EnvironmentStore, LaunchTarget, merge_env,
};

/// Loading state of one project's environments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EnvironmentLoad {
    /// The background read is still running.
    Loading,
    /// `set` reflects the stored definitions and may be changed.
    Loaded,
    /// The stored definitions could not be read; nothing is written so they are not lost.
    Failed(String),
}

/// One project's environments.
#[derive(Debug, Clone)]
pub(crate) struct ProjectEnvironments {
    pub(crate) set: EnvironmentSet,
    pub(crate) load: EnvironmentLoad,
    /// Last save error, cleared by the next successful save.
    pub(crate) save_error: Option<String>,
    /// Canonical form of the project path (agents look projects up by it).
    canonical: Option<PathBuf>,
    saving: bool,
    save_again: bool,
}

impl ProjectEnvironments {
    const fn loading() -> Self {
        Self {
            set: EnvironmentSet {
                environments: Vec::new(),
                active: None,
            },
            load: EnvironmentLoad::Loading,
            save_error: None,
            canonical: None,
            saving: false,
            save_again: false,
        }
    }
}

/// Environments of every project opened in this session.
#[derive(Debug, Default)]
pub(crate) struct EnvironmentRegistry {
    projects: HashMap<PathBuf, ProjectEnvironments>,
}

impl Global for EnvironmentRegistry {}

/// The environments of `root`, once requested with [`ensure_loaded`].
pub(crate) fn project<'a>(cx: &'a App, root: &Path) -> Option<&'a ProjectEnvironments> {
    cx.try_global::<EnvironmentRegistry>()?.projects.get(root)
}

/// Whether the environments of `root` are neither being read nor written.
pub(crate) fn can_unload(root: &Path, cx: &App) -> bool {
    project(cx, root)
        .is_none_or(|project| !project.saving && project.load != EnvironmentLoad::Loading)
}

/// The projects whose environments were requested.
pub(crate) fn loaded_projects(cx: &App) -> impl Iterator<Item = &PathBuf> {
    cx.try_global::<EnvironmentRegistry>()
        .into_iter()
        .flat_map(|registry| registry.projects.keys())
}

/// Forgets the environments of a project whose folder is about to be renamed.
pub(crate) fn forget(root: &Path, cx: &mut App) {
    if project(cx, root).is_some() {
        cx.update_global::<EnvironmentRegistry, _>(|registry, _| {
            registry.projects.remove(root);
        });
    }
}

/// Starts reading the environments of `root` unless they were read already in this session.
pub(crate) fn ensure_loaded(root: &Path, cx: &mut App) {
    if project(cx, root).is_some() {
        return;
    }
    let root = root.to_path_buf();
    cx.default_global::<EnvironmentRegistry>()
        .projects
        .insert(root.clone(), ProjectEnvironments::loading());
    cx.spawn(async move |cx| {
        let task_root = root.clone();
        let (result, canonical) = cx
            .background_executor()
            .spawn(async move {
                let store = EnvironmentStore::for_project(&task_root);
                let canonical = creso_core::remote_settings::canonicalize_project_path(&task_root);
                (store.load(), canonical)
            })
            .await;
        cx.update(|cx| {
            cx.update_global::<EnvironmentRegistry, _>(|registry, _| {
                let Some(entry) = registry.projects.get_mut(&root) else {
                    return;
                };
                entry.canonical = Some(canonical);
                match result {
                    Ok(set) => {
                        entry.set = set;
                        entry.load = EnvironmentLoad::Loaded;
                    }
                    Err(err) => {
                        tracing::warn!(%err, "could not read project environments");
                        entry.load = EnvironmentLoad::Failed(err.to_string());
                    }
                }
            });
        });
    })
    .detach();
}

/// Variables of the active environment of `root` for a new process of `target` (empty without
/// an active environment, or when it does not apply to `target`).
pub(crate) fn launch_env(cx: &App, root: &Path, target: LaunchTarget) -> Vec<(String, String)> {
    project(cx, root).map_or_default(|project| project.set.launch_vars(target))
}

/// Variables for an agent started for the project at `cwd` (a canonical project path): the
/// active environment's, if it opted in to agents, with the agent's own variables `own` on top.
pub(crate) fn agent_launch_env(
    cx: &App,
    cwd: &Path,
    own: &[(String, String)],
) -> Vec<(String, String)> {
    let environment = cx
        .try_global::<EnvironmentRegistry>()
        .and_then(|registry| {
            registry.projects.iter().find(|(root, project)| {
                root.as_path() == cwd || project.canonical.as_deref() == Some(cwd)
            })
        })
        .map_or_default(|(_, project)| project.set.launch_vars(LaunchTarget::Agent));
    if environment.is_empty() {
        own.to_vec()
    } else {
        merge_env(&environment, own)
    }
}

/// What the active environments of all projects add for agents, by canonical path.
pub(crate) fn for_agents(cx: &App) -> BTreeMap<PathBuf, Env> {
    let registry = cx.try_global::<EnvironmentRegistry>();
    let projects = registry.into_iter().flat_map(|registry| &registry.projects);
    projects
        .filter_map(|(root, project)| {
            let variables = project.set.launch_vars(LaunchTarget::Agent);
            let path = project.canonical.as_ref().unwrap_or(root);
            (!variables.is_empty()).then(|| (path.clone(), Env(variables)))
        })
        .collect()
}

/// Applies `change` to the environments of `root` and saves them in the background.
///
/// # Errors
///
/// A message when the environments are not loaded (yet), or the change's own error. Nothing
/// changes in either case.
pub(crate) fn modify<R>(
    root: &Path,
    cx: &mut App,
    change: impl FnOnce(&mut EnvironmentSet) -> Result<R, EnvironmentError>,
) -> Result<R, String> {
    let Some(current) = project(cx, root) else {
        return Err(tr!("environments.shared.open_a_project_folder_to_use").to_owned());
    };
    match &current.load {
        EnvironmentLoad::Loaded => {}
        EnvironmentLoad::Loading => {
            return Err(tr!("environments.registry.environments_are_still_loading").to_owned());
        }
        EnvironmentLoad::Failed(err) => {
            return Err(tr!(
                "environments.shared.environments_could_not_be_read",
                err
            ));
        }
    }
    let mut next = current.set.clone();
    let result = change(&mut next).map_err(|err| err.to_string())?;
    next.validate().map_err(|err| err.to_string())?;
    if next == current.set {
        return Ok(result);
    }
    let start_save = cx.update_global::<EnvironmentRegistry, _>(|registry, _| {
        let entry = registry.projects.get_mut(root)?;
        entry.set = next;
        if entry.saving {
            entry.save_again = true;
            None
        } else {
            entry.saving = true;
            Some(entry.set.clone())
        }
    });
    if let Some(snapshot) = start_save {
        save_in_background(root.to_path_buf(), snapshot, cx);
    }
    Ok(result)
}

fn save_in_background(root: PathBuf, snapshot: EnvironmentSet, cx: &App) {
    cx.spawn(async move |cx| {
        let mut snapshot = snapshot;
        loop {
            let task_root = root.clone();
            let result = cx
                .background_executor()
                .spawn(async move { EnvironmentStore::for_project(&task_root).save(&snapshot) })
                .await;
            let next = cx.update(|cx| {
                cx.update_global::<EnvironmentRegistry, _>(|registry, _| {
                    let entry = registry.projects.get_mut(&root)?;
                    entry.save_error = result.as_ref().err().map(|err| {
                        tracing::warn!(%err, "could not save project environments");
                        tr!("environments.registry.could_not_save_environments", err)
                    });
                    if entry.save_again {
                        entry.save_again = false;
                        Some(entry.set.clone())
                    } else {
                        entry.saving = false;
                        None
                    }
                })
            });
            match next {
                Some(set) => snapshot = set,
                None => break,
            }
        }
    })
    .detach();
}
