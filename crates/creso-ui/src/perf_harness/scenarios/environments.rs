//! Environment Manager (#302): Quick Open (`>Environment`) and the status bar menu's action both
//! switch the project's environment, Production asks first, and new terminals, tasks and agents
//! get the variables their environment applies to. Hiding the status bar item keeps the choice.
//!
//! These check state, not renders, so they have no baseline entry.

use std::path::{Path, PathBuf};

use creso_kit::TestAppContext;
use creso_projects::environments::{EnvVar, LaunchTarget};

use super::super::fixture::{Harness, OpenFile};
use crate::actions::ToggleStatusBarEnvironment;
use crate::environments::{ChooseEnvironment, EnvironmentChoice};
use crate::modals::{ActiveModal, QuickOpenItem};
use crate::settings_modal::SettingsCategory;

fn project_root(harness: &Harness, cx: &TestAppContext) -> PathBuf {
    harness
        .read_workspace(cx, |workspace, _| {
            workspace.explorer.root_path().map(Path::to_path_buf)
        })
        .unwrap_or_default()
}

/// Labels of the `Environment: …` rows Quick Open shows for `query`.
fn environment_rows(harness: &Harness, cx: &TestAppContext, query: &str) -> Vec<String> {
    harness.read_workspace(cx, |workspace, cx| {
        workspace
            .quick_open_items(query, cx)
            .into_iter()
            .filter_map(|item| match item {
                QuickOpenItem::Environment { label, .. } => Some(label),
                _ => None,
            })
            .collect()
    })
}

/// Name of the active environment of `root`.
fn active_name(harness: &Harness, cx: &TestAppContext, root: &Path) -> Option<String> {
    harness.read_workspace(cx, |_, cx| {
        crate::environments::project(cx, root)?
            .set
            .active_environment()
            .map(|env| env.name.clone())
    })
}

fn run_quick_open(harness: &Harness, cx: &mut TestAppContext, query: &str) {
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.open_quick_open_with_prefix(query, window, cx);
    });
    cx.simulate_keystrokes(harness.window, "enter");
    cx.run_until_parked();
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn environments_switch_from_quick_open_and_the_status_menu(cx: &mut TestAppContext) {
    let harness = Harness::boot("environments", OpenFile::Main, cx);
    let root = project_root(&harness, cx);
    assert_eq!(
        environment_rows(&harness, cx, ">environment"),
        vec![
            "Environment: New Environment",
            "Environment: Import .env…",
            "Environment: Manage Environments…",
        ],
        "a project without environments only offers to create or import one"
    );

    // Quick Open → New Environment creates one and opens Settings → Environments.
    run_quick_open(&harness, cx, ">environment new");
    let settings_open = harness.read_workspace(cx, |workspace, _| {
        matches!(&workspace.modal.active, Some(ActiveModal::Settings(settings))
            if settings.category == SettingsCategory::Environments
                && settings.environments.is_some())
    });
    assert!(settings_open, "New Environment did not open its settings");
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.dismiss_modal(window, cx);
        let added = crate::environments::modify(&root, cx, |set| {
            let first = set.environments.first().cloned();
            if let Some(mut env) = first {
                env.name = "Staging".to_owned();
                env.vars = vec![EnvVar::new("API_URL", "https://staging")];
                set.update(env)?;
            }
            Ok(set.add_with_vars("Production", vec![EnvVar::new("API_URL", "https://prod")]))
        });
        assert!(added.is_ok(), "{added:?}");
    });
    assert_eq!(active_name(&harness, cx, &root), None);

    // Quick Open switches without asking for a non-production environment.
    run_quick_open(&harness, cx, ">environment staging");
    assert_eq!(active_name(&harness, cx, &root).as_deref(), Some("Staging"));
    let (terminal, task, agent) = harness.read_workspace(cx, |_, cx| {
        (
            crate::environments::launch_env(cx, &root, LaunchTarget::Terminal),
            crate::environments::launch_env(cx, &root, LaunchTarget::Task),
            crate::environments::agent_launch_env(cx, &root, &[]),
        )
    });
    let staging = vec![("API_URL".to_owned(), "https://staging".to_owned())];
    assert_eq!(terminal, staging);
    assert_eq!(task, staging);
    assert_eq!(agent, Vec::new(), "agents need an explicit opt-in");

    // The status bar menu's action: Production asks first; Cancel keeps Staging.
    let production = harness.read_workspace(cx, |_, cx| {
        crate::environments::project(cx, &root)
            .and_then(|project| project.set.environments.last())
            .map(|env| env.id.clone())
    });
    let choose_production = ChooseEnvironment {
        choice: EnvironmentChoice::Select(production),
    };
    cx.dispatch_action(harness.window, choose_production.clone());
    cx.run_until_parked();
    assert!(
        harness.has_dialog(cx),
        "switching to Production did not ask"
    );
    harness.answer_dialog(cx, "Cancel");
    assert!(!harness.has_dialog(cx), "Cancel left the dialog open");
    assert_eq!(active_name(&harness, cx, &root).as_deref(), Some("Staging"));
    cx.dispatch_action(harness.window, choose_production);
    cx.run_until_parked();
    harness.answer_dialog(cx, "Switch");
    assert_eq!(
        active_name(&harness, cx, &root).as_deref(),
        Some("Production")
    );

    // Hiding the status bar item keeps the selection.
    cx.dispatch_action(harness.window, ToggleStatusBarEnvironment);
    cx.run_until_parked();
    let hidden =
        harness.read_workspace(cx, |workspace, _| !workspace.config.status_bar.environment);
    assert!(hidden, "the status bar item is still shown");
    assert_eq!(
        active_name(&harness, cx, &root).as_deref(),
        Some("Production")
    );

    // None returns to the inherited variables.
    cx.dispatch_action(
        harness.window,
        ChooseEnvironment {
            choice: EnvironmentChoice::Select(None),
        },
    );
    cx.run_until_parked();
    assert_eq!(active_name(&harness, cx, &root), None);
    let terminal = harness.read_workspace(cx, |_, cx| {
        crate::environments::launch_env(cx, &root, LaunchTarget::Terminal)
    });
    assert_eq!(terminal, Vec::new());
}
