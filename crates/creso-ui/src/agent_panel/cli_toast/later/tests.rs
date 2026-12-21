use creso_agents::ProviderId;

use super::{OfferedCli, announce, parse, serialize};

fn dismissed() -> Vec<OfferedCli> {
    vec![
        OfferedCli::new(ProviderId::Claude, Some("2.1.0")),
        OfferedCli::new(ProviderId::Qwen, Some("0.9.1")),
    ]
}

#[test]
fn nothing_dismissed_shows_the_toast() {
    assert!(announce([(ProviderId::Claude, Some("2.1.0"))], &[]));
}

#[test]
fn the_same_set_stays_hidden() {
    let offered = [
        (ProviderId::Qwen, Some("0.9.1")),
        (ProviderId::Claude, Some("2.1.0")),
    ];
    assert!(!announce(offered, &dismissed()));
}

#[test]
fn updating_one_of_the_dismissed_clis_keeps_it_hidden() {
    assert!(!announce([(ProviderId::Qwen, Some("0.9.1"))], &dismissed()));
}

#[test]
fn a_newer_version_shows_it_again() {
    let offered = [
        (ProviderId::Claude, Some("2.2.0")),
        (ProviderId::Qwen, Some("0.9.1")),
    ];
    assert!(announce(offered, &dismissed()));
}

#[test]
fn another_outdated_cli_shows_it_again() {
    let offered = [
        (ProviderId::Claude, Some("2.1.0")),
        (ProviderId::Qwen, Some("0.9.1")),
        (ProviderId::Grok, Some("1.0.0")),
    ];
    assert!(announce(offered, &dismissed()));
}

#[test]
fn an_unknown_version_matches_only_an_unknown_one() {
    let unknown = vec![OfferedCli::new(ProviderId::Copilot, None)];
    assert!(!announce([(ProviderId::Copilot, None)], &unknown));
    assert!(announce([(ProviderId::Copilot, Some("1.2.3"))], &unknown));
}

#[test]
fn the_saved_set_round_trips_in_a_stable_order() {
    let text = serialize(&dismissed());
    assert_eq!(text, "claude@2.1.0\nqwen@0.9.1");
    assert_eq!(parse(&text), {
        let mut sorted = dismissed();
        sorted.sort_by(|a, b| a.provider.cmp(&b.provider));
        sorted
    });
    assert_eq!(
        parse(&serialize(&[OfferedCli::new(ProviderId::Pi, None)])),
        [OfferedCli::new(ProviderId::Pi, None)]
    );
}

#[test]
fn malformed_lines_are_skipped() {
    let parsed = parse("garbage\n@1.0\nclaude@2.1.0\n\n");
    assert_eq!(parsed, [OfferedCli::new(ProviderId::Claude, Some("2.1.0"))]);
}
