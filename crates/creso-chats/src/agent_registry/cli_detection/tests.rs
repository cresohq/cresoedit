use std::collections::BTreeSet;

use creso_agents::{ALL_PROVIDERS, AgentProfilesConfig, ProviderId};

use creso_chats_client::clis::Clis;

use super::{CliDetection, DetectionScope, wanted_providers};

fn set(providers: &[ProviderId]) -> BTreeSet<ProviderId> {
    providers.iter().copied().collect()
}

fn shown(detection: &CliDetection) -> Clis {
    let mut clis = Clis::default();
    detection.show(&mut clis);
    clis
}

#[test]
fn nothing_is_detected_or_armed_at_init() {
    let mut detection = CliDetection::default();
    assert!(!shown(&detection).probing);
    assert!(
        shown(&detection).detecting(),
        "UI shows detecting before any run"
    );
    assert!(shown(&detection).is_pending(ProviderId::Codex));
    assert!(!detection.arm_refresh_timer());
    assert_eq!(detection.refresh_targets(&set(&ALL_PROVIDERS)), None);
}

#[test]
fn first_trigger_starts_exactly_one_run() {
    let mut detection = CliDetection::default();
    let wanted = set(&[ProviderId::Codex, ProviderId::Claude]);
    assert_eq!(detection.ensure(wanted.clone()), Some(wanted.clone()));
    assert!(shown(&detection).probing);
    assert_eq!(detection.ensure(wanted.clone()), None);
    assert_eq!(detection.finish(), None);
    assert!(!shown(&detection).probing);
    assert!(!shown(&detection).detecting());
    assert!(!shown(&detection).is_pending(ProviderId::Codex));
    assert_eq!(
        detection.ensure(wanted),
        None,
        "known providers are not probed again"
    );
}

#[test]
fn concurrent_triggers_share_the_run_and_queue_only_new_providers() {
    let mut detection = CliDetection::default();
    assert!(detection.ensure([ProviderId::Codex]).is_some());
    assert_eq!(detection.ensure([ProviderId::Codex]), None);
    assert_eq!(
        detection.ensure([ProviderId::Codex, ProviderId::Grok]),
        None
    );
    assert_eq!(detection.ensure([ProviderId::Grok]), None, "queued once");
    assert!(shown(&detection).is_pending(ProviderId::Grok));
    assert_eq!(detection.finish(), Some(set(&[ProviderId::Grok])));
    assert!(shown(&detection).probing);
    assert!(!shown(&detection).is_pending(ProviderId::Codex));
    assert_eq!(detection.finish(), None);
    assert!(!shown(&detection).is_pending(ProviderId::Grok));
}

#[test]
fn disabled_providers_are_only_wanted_for_settings() {
    let mut profiles = AgentProfilesConfig::default();
    profiles.set_provider_enabled(ProviderId::Cursor, false);
    profiles.set_provider_enabled(ProviderId::Copilot, false);
    let enabled = wanted_providers(DetectionScope::Enabled, &profiles);
    assert!(!enabled.contains(&ProviderId::Cursor));
    assert!(!enabled.contains(&ProviderId::Copilot));
    assert!(enabled.contains(&ProviderId::Codex));
    let all = wanted_providers(DetectionScope::All, &profiles);
    assert_eq!(all, set(&ALL_PROVIDERS));

    let mut detection = CliDetection::default();
    let started = detection.ensure(enabled.clone());
    assert_eq!(started.as_ref(), Some(&enabled));
    assert_eq!(detection.finish(), None);
    assert!(shown(&detection).is_pending(ProviderId::Cursor));
    assert_eq!(
        detection.ensure(all),
        Some(set(&[ProviderId::Copilot, ProviderId::Cursor])),
        "opening Settings → Providers probes only the providers still missing"
    );
}

#[test]
fn refresh_timer_arms_once_after_the_first_run() {
    let mut detection = CliDetection::default();
    assert!(!detection.arm_refresh_timer());
    assert!(detection.ensure([ProviderId::Codex]).is_some());
    assert!(detection.arm_refresh_timer());
    assert!(!detection.arm_refresh_timer());
    assert_eq!(
        detection.refresh_targets(&set(&ALL_PROVIDERS)),
        None,
        "nothing to refresh while the first run is in progress"
    );
    assert_eq!(detection.finish(), None);
    assert_eq!(
        detection.refresh_targets(&set(&[ProviderId::Codex, ProviderId::Pi])),
        Some(set(&[ProviderId::Codex]))
    );
    assert_eq!(detection.refresh_targets(&set(&[ProviderId::Pi])), None);
}

#[test]
fn refresh_probes_known_providers_again_after_the_current_run() {
    let mut detection = CliDetection::default();
    assert!(detection.ensure([ProviderId::Codex]).is_some());
    assert_eq!(detection.finish(), None);
    assert_eq!(
        detection.refresh([ProviderId::Codex]),
        Some(set(&[ProviderId::Codex]))
    );
    assert!(
        !shown(&detection).is_pending(ProviderId::Codex),
        "status stays shown"
    );
    assert_eq!(detection.refresh([ProviderId::Codex]), None);
    assert_eq!(detection.finish(), Some(set(&[ProviderId::Codex])));
    assert_eq!(detection.finish(), None);
    assert!(!shown(&detection).probing);
}
