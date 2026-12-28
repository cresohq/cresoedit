//! Settings → Creso Pilot (#611): the page works without the Pilot view, edits the same runner
//! the Pilot view shows, and the view's Settings button opens it.
//!
//! These check state, not renders, so they have no baseline entry.
#![expect(
    clippy::panic,
    reason = "test scenario: a missing button must fail the scenario"
)]

use creso_kit::{Modifiers, TestAppContext, VisualTestContext};
use creso_pilot::PilotSettings;

use super::super::fixture::{Harness, OpenFile};
use crate::modals::ActiveModal;
use crate::pilot::{PilotHub, PilotSettingsPage};
use crate::settings_modal::SettingsCategory;
use crate::workspace::CresoWorkspace;

/// Whether Settings shows the Pilot page with its editor.
fn page_open(harness: &Harness, cx: &TestAppContext) -> bool {
    harness.read_workspace(cx, |workspace, _| {
        matches!(&workspace.modal.active, Some(ActiveModal::Settings(settings))
            if settings.category == SettingsCategory::Pilot && settings.pilot.is_some())
    })
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn pilot_settings_open_in_the_settings_window(cx: &mut TestAppContext) {
    let harness = Harness::boot("pilot_settings", OpenFile::Main, cx);
    let project = harness.read_workspace(cx, CresoWorkspace::bound_agent_cwd);
    assert!(cx.read(|cx| PilotHub::get(&project, cx).is_none()));

    // Other pages do not create the project's runner.
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.open_settings_modal(window, cx);
        workspace.set_settings_category(SettingsCategory::Git, window, cx);
    });
    cx.run_until_parked();
    assert!(cx.read(|cx| PilotHub::get(&project, cx).is_none()));

    harness.update_workspace(cx, |workspace, window, cx| {
        crate::pilot::open_settings(workspace, Some(PilotSettingsPage::Issues), window, cx);
    });
    cx.run_until_parked();
    assert!(page_open(&harness, cx), "the page has no editor");
    let loaded = cx.read(|cx| {
        PilotHub::get(&project, cx).is_some_and(|pilot| pilot.read(cx).settings().is_some())
    });
    assert!(
        loaded,
        "opening the page did not load the project's settings"
    );

    // The Pilot view shares the runner, and its Settings button leads back to the page.
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.dismiss_modal(window, cx);
    });
    cx.simulate_keystrokes(harness.window, "secondary-alt-p");
    cx.run_until_parked();
    let shared = harness.read_workspace(cx, |workspace, cx| {
        workspace.agent_panel.read(cx).pilot_for_perf(cx) == PilotHub::get(&project, cx)
    });
    assert!(shared, "the Pilot view uses another runner");
    let mut window_cx = VisualTestContext::from_window(harness.window, cx);
    click(&mut window_cx, "pilot-settings");
    assert!(
        page_open(&harness, &window_cx),
        "the Pilot view's Settings button did not open the page"
    );

    // Edits are a draft until Save.
    let parallel = |cx: &VisualTestContext| {
        cx.read(|cx| {
            PilotHub::get(&project, cx)
                .and_then(|pilot| pilot.read(cx).settings().map(PilotSettings::max_parallel))
        })
    };
    click(&mut window_cx, "pilot-settings-Issues");
    click(&mut window_cx, "pilot-parallel-more");
    assert_eq!(parallel(&window_cx), Some(1), "the edit was saved early");
    click(&mut window_cx, "pilot-settings-cancel");
    click(&mut window_cx, "pilot-parallel-more");
    click(&mut window_cx, "pilot-parallel-more");
    click(&mut window_cx, "pilot-settings-save");
    assert_eq!(parallel(&window_cx), Some(3), "Cancel kept the first edit");
    assert!(page_open(&harness, &window_cx), "Save closed the page");

    // Escape in the label picker closes only the picker; closing Settings keeps the draft.
    click(&mut window_cx, "pilot-parallel-more");
    click(&mut window_cx, "pilot-pickup-label-button");
    window_cx.simulate_keystrokes("escape");
    assert!(
        page_open(&harness, &window_cx),
        "Escape in the label picker closed Settings"
    );
    window_cx.simulate_keystrokes("escape");
    window_cx.run_until_parked();
    assert!(
        !page_open(&harness, &window_cx),
        "Escape kept Settings open"
    );
    assert_eq!(parallel(&window_cx), Some(3), "closing saved the draft");
    click(&mut window_cx, "pilot-settings");
    click(&mut window_cx, "pilot-settings-Issues");
    click(&mut window_cx, "pilot-pickup-label-button");
    window_cx.simulate_keystrokes("b u g enter");
    window_cx.run_until_parked();
    click(&mut window_cx, "pilot-settings-save");
    assert_eq!(parallel(&window_cx), Some(4), "closing lost the draft");
    let label = window_cx.read(|cx| {
        PilotHub::get(&project, cx)
            .and_then(|pilot| Some(pilot.read(cx).settings()?.pickup_label().to_owned()))
    });
    assert_eq!(
        label.as_deref(),
        Some("bug"),
        "the typed label was not picked"
    );
}

/// Clicks the button with this debug selector.
fn click(cx: &mut VisualTestContext, selector: &'static str) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let Some(bounds) = cx.debug_bounds(selector) else {
        panic!("{selector} is not on screen");
    };
    cx.simulate_click(bounds.center(), Modifiers::default());
    cx.run_until_parked();
}
