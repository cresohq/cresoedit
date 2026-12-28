//! An invalid value in `config.toml` resets only that setting and the status bar says so, at
//! launch with a link to the file and after saving the file in the editor (#131).
//!
//! These check what a real workspace window shows; they do not count renders, so they have no
//! baseline entry.

use std::path::Path;

use creso_core::{AppConfig, SidebarPosition};
use creso_kit::TestAppContext;
use creso_kit::component::input::Position;

use super::super::fixture::{Harness, OpenFile};
use crate::actions::SaveFile;

fn notice(harness: &Harness, cx: &TestAppContext) -> Option<(String, bool)> {
    harness.read_workspace(cx, |workspace, _| {
        workspace
            .status_notice()
            .map(|(message, offers_file)| (message.to_owned(), offers_file))
    })
}

fn config_is_active(harness: &Harness, cx: &TestAppContext) -> bool {
    harness.read_workspace(cx, |workspace, _| {
        workspace
            .active_focused_doc_id()
            .and_then(|id| workspace.tabs.document(id))
            .and_then(|doc| doc.path())
            .is_some_and(|path| path.ends_with(Path::new("cresoedit").join("config.toml")))
    })
}

/// Writes `text` to `config.toml`, opens it in the editor, and saves it there.
fn save_config_in_editor(harness: &Harness, text: &str, cx: &mut TestAppContext) {
    #[expect(clippy::disallowed_methods, reason = "test setup in the sandbox HOME")]
    let written = std::fs::write(AppConfig::default_config_path(), text);
    assert!(written.is_ok(), "could not write config.toml");
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.open_settings_file(window, cx);
    });
    cx.run_until_parked();
    assert!(config_is_active(harness, cx), "config.toml did not open");
    cx.dispatch_action(harness.window, SaveFile);
    cx.run_until_parked();
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn an_invalid_value_at_launch_keeps_the_rest_and_offers_the_file(cx: &TestAppContext) {
    let harness = Harness::boot_with_config_text(
        "config_notice_launch",
        OpenFile::Main,
        |config| config.sidebar_position = SidebarPosition::Left,
        "shortcut_style = \"windows\"\n",
        cx,
    );
    let (onboarding, sidebar) = harness.read_workspace(cx, |workspace, _| {
        (
            workspace.config.onboarding_completed,
            workspace.config.sidebar_position,
        )
    });
    assert!(onboarding, "one invalid value reset the onboarding");
    assert_eq!(sidebar, SidebarPosition::Left, "a valid setting was reset");
    let (message, offers_file) = notice(&harness, cx).unwrap_or_default();
    assert!(!message.is_empty(), "no notice after launch");
    assert!(message.contains("shortcut_style"), "{message}");
    assert!(offers_file, "the notice does not offer to open config.toml");

    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.open_settings_file(window, cx);
    });
    cx.run_until_parked();
    assert!(config_is_active(&harness, cx), "config.toml did not open");
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn saving_config_with_an_invalid_value_says_what_was_ignored(cx: &mut TestAppContext) {
    let harness = Harness::boot("config_notice_save", OpenFile::Main, cx);
    assert_eq!(
        notice(&harness, cx).map(|(_, offers_file)| offers_file),
        Some(false),
        "a valid config.toml shows a launch notice"
    );

    save_config_in_editor(
        &harness,
        "schema_version = 1\nonboarding_completed = true\nsidebar_position = \"left\"\ntab_size = \"wide\"\n",
        cx,
    );
    let sidebar = harness.read_workspace(cx, |workspace, _| workspace.config.sidebar_position);
    assert_eq!(
        sidebar,
        SidebarPosition::Left,
        "the valid values were not applied"
    );
    let (message, offers_file) = notice(&harness, cx).unwrap_or_default();
    assert!(
        !message.is_empty(),
        "no notice after saving an invalid value"
    );
    assert!(message.contains("tab_size"), "{message}");
    assert!(!offers_file, "the open file does not need a link to itself");

    // Break the open file on its empty last line and save it again.
    harness.update_focused_editor(cx, |state, window, cx| {
        state.set_cursor_position(Position::new(4, 0), window, cx);
    });
    cx.simulate_input(harness.window, "x = = 1");
    cx.run_until_parked();
    cx.dispatch_action(harness.window, SaveFile);
    cx.run_until_parked();
    let sidebar = harness.read_workspace(cx, |workspace, _| workspace.config.sidebar_position);
    assert_eq!(
        sidebar,
        SidebarPosition::Left,
        "a file that is not TOML was applied"
    );
    let (message, _) = notice(&harness, cx).unwrap_or_default();
    assert!(
        !message.is_empty(),
        "no notice after saving a file that is not TOML"
    );
    assert!(message.contains("not valid TOML"), "{message}");
}
