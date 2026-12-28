//! Exercise the real settings page, including its allowlist toggle.
use super::super::fixture::{Harness, OpenFile};
use crate::settings_modal::SettingsCategory;
use creso_core::agent_delegation::DelegationTarget;
use creso_kit::{Modifiers, TestAppContext, VisualTestContext};

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn delegation_switch_preserves_roles_and_model(cx: &TestAppContext) {
    let mut target = DelegationTarget::new("codex", None);
    target.model = Some("example".into());
    target.roles = vec!["explore".into(), "legacy".into()];
    let harness = Harness::boot_with(
        "delegation_page",
        OpenFile::Main,
        |config| {
            config.agent_delegation.enabled = true;
            config.agent_delegation.targets.push(target.clone());
        },
        cx,
    );
    harness.update_workspace(cx, |ws, window, cx| {
        ws.open_settings_modal(window, cx);
        ws.set_settings_category(SettingsCategory::Delegation, window, cx);
    });
    let mut visual = VisualTestContext::from_window(harness.window, cx);
    for enabled in [false, true] {
        visual.update(|window, _| window.refresh());
        visual.run_until_parked();
        let bounds = visual.debug_bounds("delegation-switch-0");
        assert!(
            bounds.is_some(),
            "Delegation page should show the configured agent"
        );
        if let Some(bounds) = bounds {
            visual.simulate_click(bounds.center(), Modifiers::default());
            visual.run_until_parked();
        }
        target.enabled = enabled;
        harness.read_workspace(cx, |ws, _| {
            assert_eq!(ws.config.agent_delegation.targets.first(), Some(&target));
        });
    }
}
