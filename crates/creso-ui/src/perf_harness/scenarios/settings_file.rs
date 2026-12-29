//! Settings → Open config.toml in editor shows the file even while the fullscreen AI workspace
//! covers the editor (#121).
//!
//! These replay the button in a real workspace window and check what is shown; they do not
//! count renders, so they have no baseline entry.

use std::path::Path;

use creso_core::AppConfig;
use creso_kit::{Focusable, TestAppContext};

use super::super::fixture::{Harness, OpenFile};
use crate::workspace::pull_requests::open_pilot_view;

fn is_config(path: &Path) -> bool {
    path.ends_with(Path::new("cresoedit").join("config.toml"))
}

/// Checks that the editor is in front with `config.toml` as its focused, active tab.
fn assert_editor_shows_config(harness: &Harness, cx: &TestAppContext) {
    let (ai_workspace, modal, config_active, editor_focused) =
        harness.read_window(cx, |workspace, window, cx| {
            let active = workspace.active_focused_doc_id();
            (
                workspace.agent_fullscreen_open,
                workspace.modal.active.is_some(),
                active
                    .and_then(|id| workspace.tabs.document(id))
                    .and_then(|doc| doc.path())
                    .is_some_and(is_config),
                active
                    .and_then(|id| workspace.editors.get(&id))
                    .is_some_and(|slot| slot.state.read(cx).focus_handle(cx).is_focused(window)),
            )
        });
    assert!(
        !ai_workspace,
        "the fullscreen AI workspace still covers the editor"
    );
    assert!(!modal, "the Settings modal is still open");
    assert!(config_active, "config.toml is not the active tab");
    assert!(editor_focused, "the editor does not hold the focus");
}

/// How many tabs show `config.toml`.
fn config_tabs(harness: &Harness, cx: &TestAppContext) -> usize {
    harness.read_workspace(cx, |workspace, _| {
        workspace
            .tabs
            .documents()
            .iter()
            .filter(|doc| doc.path().is_some_and(is_config))
            .count()
    })
}

fn open_pilot(harness: &Harness, cx: &TestAppContext) {
    harness.update_workspace(cx, open_pilot_view);
    let pilot = harness.read_workspace(cx, |workspace, cx| {
        (
            workspace.agent_fullscreen_open,
            workspace.agent_panel.read(cx).shows_pilot(),
        )
    });
    assert_eq!(pilot, (true, true), "Creso Pilot did not open");
}

/// Opens Settings and clicks Open config.toml in editor.
fn click_open_config(harness: &Harness, cx: &TestAppContext) {
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.open_settings_modal(window, cx);
    });
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.open_settings_file_from_modal(window, cx);
    });
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn open_config_from_settings_leaves_creso_pilot(cx: &TestAppContext) {
    let harness = Harness::boot("open_config_from_pilot", OpenFile::Main, cx);
    open_pilot(&harness, cx);
    // The button creates a missing config.toml first; `boot` checked that this is the sandbox.
    let config = AppConfig::default_config_path();
    #[expect(clippy::disallowed_methods, reason = "test setup in the sandbox HOME")]
    let removed = std::fs::remove_file(&config);
    assert!(removed.is_ok(), "could not remove {}", config.display());

    click_open_config(&harness, cx);
    assert_editor_shows_config(&harness, cx);
    assert_eq!(config_tabs(&harness, cx), 1);

    // ⌘I returns to Creso Pilot.
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.with_chat(cx, |chat, cx| chat.toggle_agent_fullscreen(window, cx));
    });
    let pilot = harness.read_workspace(cx, |workspace, cx| {
        (
            workspace.agent_fullscreen_open,
            workspace.agent_panel.read(cx).shows_pilot(),
        )
    });
    assert_eq!(pilot, (true, true), "reopening did not show Creso Pilot");
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn open_config_from_settings_reuses_its_tab(cx: &TestAppContext) {
    let harness = Harness::boot("open_config_already_open", OpenFile::Main, cx);
    // With the editor visible the button behaves as before.
    click_open_config(&harness, cx);
    assert_editor_shows_config(&harness, cx);

    // Bring the other file to the front, then open Pilot and click again.
    let main = harness.read_workspace(cx, |workspace, _| {
        workspace
            .tabs
            .documents()
            .iter()
            .find(|doc| doc.path().is_some_and(|path| path.ends_with("src/main.rs")))
            .map(creso_core::Document::id)
    });
    assert!(main.is_some(), "src/main.rs is not open");
    if let Some(main) = main {
        harness.update_workspace(cx, |workspace, window, cx| {
            workspace.activate_open_tab(main, window, cx);
        });
    }
    open_pilot(&harness, cx);

    click_open_config(&harness, cx);
    assert_editor_shows_config(&harness, cx);
    assert_eq!(config_tabs(&harness, cx), 1, "config.toml opened twice");
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn global_instructions_open_as_an_empty_file(cx: &TestAppContext) {
    let harness = Harness::boot("open_global_instructions", OpenFile::Main, cx);
    let path = creso_core::paths::global_instructions_path();
    harness.update_workspace(cx, |workspace, window, cx| {
        crate::settings_modal::global_instructions::open(workspace, window, cx);
    });
    let active = harness.read_workspace(cx, |workspace, _| {
        workspace
            .active_focused_doc_id()
            .and_then(|id| workspace.tabs.document(id))
            .and_then(|doc| doc.path())
            .map(Path::to_path_buf)
    });
    assert_eq!(active.as_deref(), Some(path.as_path()));
    #[expect(clippy::disallowed_methods, reason = "reads the sandbox HOME")]
    let text = std::fs::read_to_string(&path).ok();
    assert_eq!(text.as_deref(), Some(""));
}
