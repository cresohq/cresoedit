//! Workspace Profiles (#304): saving the current setup, switching from Quick Open, keeping
//! unsaved edits, staying out of other windows, removing the active profile, and restoring a
//! project's profile when it opens again.
//!
//! These check state, not renders, so they have no baseline entry.

use std::path::{Path, PathBuf};

use creso_kit::{AnyWindowHandle, TestAppContext};

use super::super::fixture::{Harness, OpenFile};
use crate::modals::QuickOpenItem;
use crate::workspace::CresoWorkspace;
use crate::workspace_profiles as profiles;

/// Labels of the `Workspace Profile: …` rows Quick Open shows for `query`.
fn profile_rows(harness: &Harness, cx: &TestAppContext, query: &str) -> Vec<String> {
    harness.read_workspace(cx, |workspace, cx| {
        workspace
            .quick_open_items(query, cx)
            .into_iter()
            .filter_map(|item| match item {
                QuickOpenItem::Profile { label, .. } => Some(label),
                _ => None,
            })
            .collect()
    })
}

fn active_name(workspace: &CresoWorkspace, cx: &creso_kit::App) -> Option<String> {
    profiles::active_profile(workspace, cx).map(|profile| profile.name.clone())
}

fn saved_font_size(harness: &Harness, cx: &TestAppContext, name: &str) -> Option<f32> {
    harness.read_workspace(cx, |_, cx| {
        profiles::saved_profiles(cx)
            .iter()
            .find(|profile| profile.name == name)
            .and_then(|profile| profile.settings.font_size)
    })
}

fn run_quick_open(harness: &Harness, cx: &mut TestAppContext, query: &str) {
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.open_quick_open_with_prefix(query, window, cx);
    });
    cx.simulate_keystrokes(harness.window, "enter");
    cx.run_until_parked();
}

/// Reads the workspace of another window (`None` when it shows none).
fn read_other<R>(
    window: AnyWindowHandle,
    cx: &TestAppContext,
    read: impl FnOnce(&CresoWorkspace, &creso_kit::App) -> R,
) -> Option<R> {
    let result = cx.update(|cx| {
        window.update(cx, |_, window, cx| {
            let view = creso_kit::base::Root::read(window, cx).view().clone();
            view.downcast::<CresoWorkspace>()
                .ok()
                .map(|workspace| read(workspace.read(cx), cx))
        })
    });
    result.ok().flatten()
}

fn project_root(harness: &Harness, cx: &TestAppContext) -> PathBuf {
    harness
        .read_workspace(cx, |workspace, _| {
            workspace.explorer.root_path().map(Path::to_path_buf)
        })
        .unwrap_or_default()
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn workspace_profiles_switch_restore_and_stay_isolated(cx: &mut TestAppContext) {
    let harness = Harness::boot_with(
        "workspace_profiles",
        OpenFile::Main,
        |config| config.autosave = false,
        cx,
    );
    assert_eq!(
        profile_rows(&harness, cx, ">workspace profile"),
        vec!["Workspace Profile: Save or Manage Profiles…"],
        "without profiles only Save or Manage is offered"
    );
    save_wide_and_focus(&harness, cx);
    switch_keeps_unsaved_edits(&harness, cx);
    other_window_stays_isolated(&harness, cx);
    restore_and_removal(&harness, cx);
}

/// Saves the default setup as "Wide", then a changed one as "Focus".
fn save_wide_and_focus(harness: &Harness, cx: &TestAppContext) {
    harness.update_workspace(cx, |workspace, _, cx| {
        let saved = profiles::create_from_current(workspace, "Wide", cx);
        assert!(saved.is_ok(), "{saved:?}");
    });
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.toggle_sidebar(window, cx);
        workspace.config.font_size = 18.0;
        workspace.persist_config_async(cx);
    });
    assert_eq!(
        saved_font_size(harness, cx, "Wide"),
        Some(creso_core::DEFAULT_FONT_SIZE),
        "changing the window overwrote the saved profile"
    );
    harness.update_workspace(cx, |workspace, _, cx| {
        let saved = profiles::create_from_current(workspace, "Focus", cx);
        assert!(saved.is_ok(), "{saved:?}");
    });
    let active = harness.read_workspace(cx, active_name);
    assert_eq!(active.as_deref(), Some("Focus"));
}

/// An unsaved edit survives a switch from Quick Open.
fn switch_keeps_unsaved_edits(harness: &Harness, cx: &mut TestAppContext) {
    harness.focus_editor(cx);
    cx.simulate_input(harness.window, "draft");
    cx.run_until_parked();
    run_quick_open(harness, cx, ">workspace profile use wide");
    let (active, sidebar, font, dirty) = harness.read_workspace(cx, |workspace, cx| {
        (
            active_name(workspace, cx),
            workspace.config.sidebar_visible,
            workspace.config.font_size,
            workspace
                .tabs
                .documents()
                .iter()
                .any(creso_core::Document::is_dirty),
        )
    });
    assert_eq!(active.as_deref(), Some("Wide"));
    assert!(sidebar, "the profile's sidebar was not restored");
    assert!((font - creso_core::DEFAULT_FONT_SIZE).abs() < f32::EPSILON);
    assert!(dirty, "the switch lost the unsaved edit");
    assert!(harness.focused_text(cx).starts_with("draft"));
}

/// A second window keeps its own profile choice and layout; shared settings follow.
fn other_window_stays_isolated(harness: &Harness, cx: &mut TestAppContext) {
    cx.update(crate::app_state::open_new_empty_window);
    cx.run_until_parked();
    let second = cx.windows().into_iter().find(|w| *w != harness.window);
    assert!(second.is_some(), "the second window did not open");
    let Some(second) = second else {
        return;
    };
    let before = read_other(second, cx, |ws, _| ws.config.sidebar_visible);
    run_quick_open(harness, cx, ">workspace profile use focus");
    let after = read_other(second, cx, |ws, cx| {
        (
            active_name(ws, cx),
            ws.config.sidebar_visible,
            ws.config.font_size,
        )
    });
    assert!(
        before.is_some() && after.is_some(),
        "the second window shows no workspace"
    );
    let (Some(before), Some((active, sidebar, font))) = (before, after) else {
        return;
    };
    assert_eq!(active, None, "the other window's profile changed");
    assert_eq!(sidebar, before, "the other window's layout changed");
    assert!(
        (font - 18.0).abs() < f32::EPSILON,
        "the shared editor font did not follow"
    );
}

/// Opening the project again restores its profile; a removed profile is no longer restored.
fn restore_and_removal(harness: &Harness, cx: &TestAppContext) {
    let root = project_root(harness, cx);
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.config.font_size = 22.0;
        profiles::apply_assigned(workspace, &root, window, cx);
    });
    let font = harness.read_workspace(cx, |workspace, _| workspace.config.font_size);
    assert!(
        (font - 18.0).abs() < f32::EPSILON,
        "the project's profile was not restored"
    );

    // Removing the active profile keeps the setup and leaves the project without one.
    let focus = harness.read_workspace(cx, |workspace, cx| {
        profiles::active_profile(workspace, cx).map(|profile| profile.id.clone())
    });
    harness.update_workspace(cx, |workspace, _, cx| {
        profiles::remove(workspace, focus.as_deref().unwrap_or_default(), cx);
    });
    let (active, sidebar, font) = harness.read_workspace(cx, |workspace, cx| {
        (
            active_name(workspace, cx),
            workspace.config.sidebar_visible,
            workspace.config.font_size,
        )
    });
    assert_eq!(active, None);
    assert!(!sidebar);
    assert!((font - 18.0).abs() < f32::EPSILON);
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.config.font_size = 13.0;
        profiles::apply_assigned(workspace, &root, window, cx);
    });
    let font = harness.read_workspace(cx, |workspace, _| workspace.config.font_size);
    assert!(
        (font - 13.0).abs() < f32::EPSILON,
        "a removed profile was still restored"
    );
}
