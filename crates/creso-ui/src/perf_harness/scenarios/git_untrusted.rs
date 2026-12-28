//! A repository Git does not trust yet: the Git panel offers the command that allows it, and
//! shows the repository once Git opens it.
//!
//! These check behavior, not render counts, so they have no baseline entry.
#![expect(
    clippy::panic,
    reason = "test scenario: a broken fixture must fail the scenario"
)]

use std::sync::Arc;

use creso_git::UntrustedRepository;
use creso_kit::{Modifiers, TestAppContext, VisualTestContext};

use super::super::fixture::{Harness, OpenFile};
use crate::actions::ToggleGitPanel;

const COMMAND: &str = "git config --global --add safe.directory '%(prefix)///server/share/repo'";

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn an_untrusted_repository_shows_its_command_until_git_opens_it(cx: &mut TestAppContext) {
    let harness = Harness::boot("git_untrusted", OpenFile::Main, cx);
    // As if Git had refused the fixture's repository when the project was opened.
    harness.update_workspace(cx, |ws, _, cx| {
        let Some(path) = ws.explorer.root_path().map(std::path::Path::to_path_buf) else {
            panic!("the fixture has no project");
        };
        ws.git.repo = None;
        ws.git.summary = None;
        ws.git.untrusted = Some(Arc::new(UntrustedRepository {
            path,
            trust_command: COMMAND.to_owned(),
        }));
        cx.notify();
    });
    cx.dispatch_action(harness.window, ToggleGitPanel);

    let mut window_cx = VisualTestContext::from_window(harness.window, cx);
    window_cx.run_until_parked();
    let Some(copy) = window_cx.debug_bounds("git-copy-trust-command") else {
        panic!("the Git panel has no button to copy the command");
    };
    window_cx.simulate_click(copy.center(), Modifiers::default());
    let copied = window_cx
        .read(creso_kit::App::read_from_clipboard)
        .and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some(COMMAND));

    // The fixture's repository really opens, as after the user ran the command.
    harness.update_workspace(cx, |ws, window, cx| ws.refresh_git_async(window, cx));
    cx.run_until_parked();
    let (opened, untrusted) = harness.read_workspace(cx, |ws, _| {
        (ws.git.summary.is_some(), ws.git.untrusted.is_some())
    });
    assert!(opened, "the repository was not opened after a refresh");
    assert!(!untrusted, "the notice is still shown");
}
