//! First-run and re-runnable setup wizard (#430): full step walk (Back/Next), lazy CLI
//! probing (#309), default agent persistence, Git profile creation without deleting existing
//! profiles, Escape / Dismiss handling (#95), and **Help → Run Setup Again**.
//!
//! Checks state and full GPUI rendering without baseline entries.

use creso_agents::ProviderId;
use creso_core::GitProfile;
use creso_kit::TestAppContext;
use creso_ui_agents::editor::AppChats as _;

use super::super::fixture::{Harness, OpenFile};
use crate::actions::{DismissModal, RunSetupWizard};
use crate::agent_registry::SharedCliState;
use crate::modals::ActiveModal;
use crate::onboarding::{OnboardingCloseRequest, OnboardingStep};
use crate::workspace::CresoWorkspace;
use creso_ui_chat::speech_models::{LIVE_VOICE, SpeechModelState, SpeechModels};

fn active_step(harness: &Harness, cx: &TestAppContext) -> Option<OnboardingStep> {
    harness.read_workspace(cx, |workspace, _| match &workspace.modal.active {
        Some(ActiveModal::Onboarding(state)) => Some(state.step),
        _ => None,
    })
}

/// The wizard's checkboxes for the MCP server and for proposing changes.
fn agent_access(harness: &Harness, cx: &TestAppContext) -> Option<(bool, bool)> {
    harness.read_workspace(cx, |workspace, _| match &workspace.modal.active {
        Some(ActiveModal::Onboarding(state)) => {
            Some((state.enable_cresoedit_mcp, state.enable_agent_setup))
        }
        _ => None,
    })
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn onboarding_wizard_walks_all_steps_lazily_and_reruns_safely(cx: &mut TestAppContext) {
    let harness = Harness::boot_with(
        "onboarding_wizard",
        OpenFile::Main,
        |config| {
            config.onboarding_completed = false;
            config.agent_dock_visible = false;
            config
                .git_profiles
                .push(GitProfile::new("Existing", "Ada", "ada@example.com"));
        },
        cx,
    );

    assert_eq!(active_step(&harness, cx), Some(OnboardingStep::Welcome));

    // Backdrop dismiss must leave the first-run wizard open (#95).
    harness.update_workspace(cx, CresoWorkspace::dismiss_modal);
    assert_eq!(active_step(&harness, cx), Some(OnboardingStep::Welcome));

    // Both agent checkboxes start checked on a first run.
    assert_eq!(agent_access(&harness, cx), Some((true, true)));

    // CLI probing must NOT have started while still on Welcome (#309).
    let cli_started_early = harness.read_workspace(cx, |_, cx| {
        cx.chat_state::<SharedCliState>()
            .is_some_and(|cli| !cli.cli_statuses.is_empty())
    });
    assert!(!cli_started_early);

    // Advance step-by-step through the entire wizard and render each step.
    let expected: &[OnboardingStep] = if cfg!(any(target_os = "macos", windows)) {
        &[
            OnboardingStep::Theme,
            OnboardingStep::Agents,
            OnboardingStep::GitIdentity,
            OnboardingStep::Extensions,
            OnboardingStep::Dictation,
            OnboardingStep::ReadAloud,
            OnboardingStep::Project,
            OnboardingStep::GoodToKnow,
        ]
    } else {
        &[
            OnboardingStep::Shortcuts,
            OnboardingStep::Theme,
            OnboardingStep::Agents,
            OnboardingStep::GitIdentity,
            OnboardingStep::Extensions,
            OnboardingStep::Dictation,
            OnboardingStep::ReadAloud,
            OnboardingStep::Project,
            OnboardingStep::GoodToKnow,
        ]
    };

    for &step in expected {
        harness.update_workspace(cx, CresoWorkspace::advance_onboarding);
        cx.run_until_parked();
        assert_eq!(active_step(&harness, cx), Some(step));
        // The Dictation step is the first to look for downloaded models.
        let models_probed = cx.read(|cx| cx.global::<SpeechModels>().probe_started());
        let at_dictation = expected
            .iter()
            .position(|s| *s == OnboardingStep::Dictation);
        let at_step = expected.iter().position(|s| *s == step);
        assert_eq!(models_probed, at_step >= at_dictation, "{step:?}");

        if step == OnboardingStep::Agents {
            harness.update_workspace(cx, |ws, _, cx| {
                ws.with_chat(cx, |chat, cx| {
                    chat.toggle_onboarding_agent(ProviderId::Claude, cx);
                    // Deselecting the initial default moves the default to the remaining agent.
                    chat.toggle_onboarding_agent(ProviderId::Antigravity, cx);
                });
            });
            let enabled = harness.read_workspace(cx, |ws, cx| {
                ws.chat()
                    .agent_state(cx)
                    .profiles
                    .is_provider_enabled(ProviderId::Claude)
            });
            assert!(enabled);
        }
    }

    // Continue alone turned nothing on and downloaded nothing.
    assert!(!reads_aloud(&harness, cx));
    assert_ne!(voice(cx), SpeechModelState::Installing);

    // Back moves to Project, Next returns to GoodToKnow, then Finish closes & marks completed.
    harness.update_workspace(cx, CresoWorkspace::retreat_onboarding);
    assert_eq!(active_step(&harness, cx), Some(OnboardingStep::Project));
    harness.update_workspace(cx, CresoWorkspace::advance_onboarding);
    assert_eq!(active_step(&harness, cx), Some(OnboardingStep::GoodToKnow));
    harness.update_workspace(cx, CresoWorkspace::advance_onboarding);
    assert_eq!(active_step(&harness, cx), None);
    assert!(harness.read_workspace(cx, |ws, _| ws.config.onboarding_completed));

    // Help → Run Setup Again re-opens the wizard with existing choices preserved.
    cx.dispatch_action(harness.window, RunSetupWizard);
    cx.run_until_parked();
    assert_eq!(active_step(&harness, cx), Some(OnboardingStep::Welcome));
    let (is_rerun, profile_count, default_agent) = harness.read_workspace(cx, |ws, cx| {
        let rerun = matches!(
            &ws.modal.active,
            Some(ActiveModal::Onboarding(state)) if state.is_rerun
        );
        (
            rerun,
            ws.config.git_profiles.len(),
            ws.chat().agent_state(cx).profiles.default_provider,
        )
    });
    assert!(is_rerun);
    assert_eq!(profile_count, 1);
    assert_eq!(default_agent, ProviderId::Claude);

    // Escape closes the re-run wizard cleanly.
    cx.dispatch_action(harness.window, DismissModal);
    cx.run_until_parked();
    assert_eq!(active_step(&harness, cx), None);
}

fn reads_aloud(harness: &Harness, cx: &TestAppContext) -> bool {
    harness.read_workspace(cx, |workspace, _| workspace.config.read_aloud)
}

fn voice(cx: &TestAppContext) -> SpeechModelState {
    cx.read(|cx| cx.global::<SpeechModels>().status(LIVE_VOICE).clone())
}

fn go_to(harness: &Harness, cx: &TestAppContext, step: OnboardingStep) {
    while let Some(active) = active_step(harness, cx)
        && active != step
    {
        harness.update_workspace(cx, CresoWorkspace::advance_onboarding);
    }
    assert_eq!(active_step(harness, cx), Some(step));
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_setup_turns_on_reading_aloud_only_where_the_voice_runs(cx: &mut TestAppContext) {
    let harness = Harness::boot_with(
        "setup_read_aloud",
        OpenFile::Main,
        |config| config.onboarding_completed = false,
        cx,
    );
    let pretend = |state, cx: &TestAppContext| {
        cx.update(|cx| SpeechModels::pretend(LIVE_VOICE, state, cx));
        cx.run_until_parked();
    };

    go_to(&harness, cx, OnboardingStep::ReadAloud);
    pretend(SpeechModelState::Unsupported, cx);
    harness.click(cx, "switch-Read replies aloud");
    assert!(!reads_aloud(&harness, cx));

    pretend(SpeechModelState::Available, cx);
    harness.click(cx, "switch-Read replies aloud");
    assert!(reads_aloud(&harness, cx));

    // The choice and a running download outlive the wizard, also when it is skipped.
    pretend(SpeechModelState::Installing, cx);
    harness.update_workspace(cx, |ws, window, cx| {
        ws.close_onboarding(OnboardingCloseRequest::Skip, window, cx);
    });
    assert_eq!(active_step(&harness, cx), None);
    assert!(reads_aloud(&harness, cx));
    assert_eq!(voice(cx), SpeechModelState::Installing);

    // Run Setup Again starts from the saved choice: one click turns it off.
    pretend(SpeechModelState::Installed, cx);
    cx.dispatch_action(harness.window, RunSetupWizard);
    cx.run_until_parked();
    go_to(&harness, cx, OnboardingStep::ReadAloud);
    assert!(reads_aloud(&harness, cx));
    harness.click(cx, "switch-Read replies aloud");
    assert!(!reads_aloud(&harness, cx));
}
