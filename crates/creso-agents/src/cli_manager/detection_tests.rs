use super::update_check::{displayed_version, normalize_version_token, version_is_newer};
use super::{ProviderId, probe_detected_cli};

#[test]
fn normalizes_and_compares_cli_versions() {
    assert_eq!(
        normalize_version_token("codex-cli 0.172.0"),
        Some("0.172.0")
    );
    assert_eq!(normalize_version_token("rust-v0.172.0"), Some("0.172.0"));
    assert_eq!(normalize_version_token("1.5.19"), Some("1.5.19"));
    assert_eq!(
        normalize_version_token("2026.11.22-e9042b2"),
        Some("2026.11.22-e9042b2")
    );

    assert!(!version_is_newer("0.172.0", "0.172.0"));
    assert!(version_is_newer("0.173.0", "0.172.0"));
    assert!(!version_is_newer("0.171.0", "0.172.0"));
    assert!(version_is_newer("1.5.20", "1.5.19"));
    assert!(version_is_newer("2026.11.23-aaaaaaa", "2026.11.22-e9042b2"));

    // Copilot ends its `--version` line with a period.
    assert_eq!(
        normalize_version_token("GitHub Copilot CLI 1.0.123."),
        Some("1.0.123")
    );
    assert!(!version_is_newer("1.0.123", "GitHub Copilot CLI 1.0.123."));
    assert!(version_is_newer("1.0.124", "GitHub Copilot CLI 1.0.123."));

    // OpenCode puts its name before the `v`.
    assert_eq!(normalize_version_token("opencode v2.7.0"), Some("2.7.0"));
    assert!(!version_is_newer("2.7.0", "opencode v2.7.0"));
    assert!(version_is_newer("2.7.1", "opencode v2.7.0"));
}

#[test]
fn shows_the_version_without_the_program_name() {
    for (line, shown) in [
        ("opencode v2.7.0", "2.7.0"),
        ("GitHub Copilot CLI 1.0.123.", "1.0.123"),
        ("2026.11.22-e9042b2", "2026.11.22-e9042b2"),
        ("version unknown", "version unknown"),
    ] {
        assert_eq!(displayed_version(line.to_owned()), shown, "{line}");
    }
}

#[test]
fn unresolved_binary_is_reported_as_not_installed() {
    let status = probe_detected_cli(ProviderId::Codex, None, false);
    assert_eq!(status.provider, ProviderId::Codex);
    assert!(!status.healthy);
    assert_eq!(status.detail.as_deref(), Some("Not installed"));
    assert!(status.binary_path.is_none());
    assert!(status.version.is_none());
    assert!(status.install_method.is_none());
    assert!(status.update_available.is_none());
}

#[test]
fn binary_disappearing_after_discovery_is_reported_as_launch_failure() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let binary = dir.path().join("missing");
    let status = probe_detected_cli(ProviderId::Codex, Some(binary.clone()), true);
    assert_eq!(status.binary_path, Some(binary));
    assert!(!status.healthy);
    assert!(status.version.is_none());
    assert!(
        status
            .detail
            .is_some_and(|detail| detail.starts_with("failed to launch "))
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn pi_adapter_reports_version_via_acp() -> Result<(), Box<dyn std::error::Error>> {
    use super::probe_cli_version;

    let dir = tempfile::tempdir()?;
    let binary = dir.path().join("pi-acp");
    crate::test_support::write_script(
        &binary,
        r#"#!/bin/sh
[ "$#" -eq 0 ] || exit 1
IFS= read -r request || exit 1
case "$request" in
    *'"method":"initialize"'*) printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"version":"0.0.35"}}}' ;;
    *) exit 1 ;;
esac
"#,
    )?;
    assert_eq!(
        probe_cli_version(ProviderId::Pi, &binary)?.as_deref(),
        Some("0.0.35")
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn probe_distinguishes_outdated_current_and_unavailable_versions() -> std::io::Result<()> {
    use super::{InstallMethod, detect_cli};

    let dir = tempfile::tempdir()?;
    let binary = dir.path().join("cursor");
    crate::test_support::write_script(&binary, "")?;
    for (current, latest, expected) in [
        ("1.9.0", "1.10.0", Some(true)),
        ("1.10.0", "1.10.0", Some(false)),
        ("1.11.0", "1.10.0", Some(false)),
        ("1.10.0", "", None),
    ] {
        crate::test_support::write_script(
            &binary,
            &format!(
                r#"#!/bin/sh
case "$*" in
  --version) printf '%s\n' '{current}' ;;
  'about --format json') printf '%s\n' '{{"cliVersion":"{current}","latestVersion":"{latest}"}}' ;;
  *) exit 1 ;;
esac
"#
            ),
        )?;
        let status = detect_cli(ProviderId::Cursor, Some(&binary));
        assert!(status.healthy);
        assert_eq!(status.install_method, Some(InstallMethod::Custom));
        assert_eq!(status.version.as_deref(), Some(current));
        assert_eq!(status.latest_version.as_deref(), expected.map(|_| latest));
        assert_eq!(status.update_available, expected);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn community_grok_binary_is_reported_as_a_different_cli() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let binary = dir.path().join("grok");
    crate::test_support::write_script(
        &binary,
        "#!/bin/sh\nprintf '%s\\n' '@vibe-kit/grok-cli 0.0.34'\n",
    )?;
    let status = probe_detected_cli(ProviderId::Grok, Some(binary), false);
    assert!(!status.healthy);
    assert!(status.version.is_none());
    assert_eq!(
        status.detail.as_deref(),
        Some(super::binary_identity::FOREIGN_GROK_DETAIL)
    );
    Ok(())
}

#[test]
fn parallel_probes_keep_the_requested_order_and_overlap() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    let providers = [ProviderId::Pi, ProviderId::Codex, ProviderId::Claude];
    let running = AtomicUsize::new(0);
    let peak = AtomicUsize::new(0);
    let statuses = super::probe_in_parallel(&providers, |provider| {
        let now = running.fetch_add(1, Ordering::SeqCst) + 1;
        peak.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(50));
        running.fetch_sub(1, Ordering::SeqCst);
        probe_detected_cli(provider, None, false)
    });
    let order: Vec<_> = statuses.iter().map(|status| status.provider).collect();
    assert_eq!(order, providers);
    assert!(
        peak.load(Ordering::SeqCst) > 1,
        "probes ran one after another"
    );
}

#[test]
fn panicking_probe_reports_an_unhealthy_status() {
    let statuses = super::probe_in_parallel(&[ProviderId::Codex, ProviderId::Grok], |provider| {
        assert_ne!(provider, ProviderId::Grok, "probe failed");
        probe_detected_cli(provider, None, false)
    });
    assert_eq!(statuses.len(), 2);
    let grok = statuses
        .get(1)
        .map(|status| (status.provider, status.healthy));
    assert_eq!(grok, Some((ProviderId::Grok, false)));
}
