use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process, test_kill_process};

use super::cache::QuotaCache;
use super::{AcpQuotaRefresher, QuotaProbeSpec, probe_provider_quota_in};
use crate::{
    AccountProfile, AgentEvent, ApprovalMode, ProviderId, SessionLaunchSpec, UsageSnapshot,
};

/// A probe that waits for the mock's background helper (`sleep 60`) counts as hung after this.
/// Far below the helper's lifetime and far above a normal probe, also on a loaded machine.
const HUNG_AFTER: Duration = Duration::from_secs(20);

struct HelperPidsGuard {
    pid_file: PathBuf,
}

impl HelperPidsGuard {
    const fn new(pid_file: PathBuf) -> Self {
        Self { pid_file }
    }

    fn helper_pids(&self) -> Vec<Pid> {
        let Ok(raw) = fs::read_to_string(&self.pid_file) else {
            return Vec::new();
        };
        raw.lines()
            .filter_map(|line| line.trim().parse::<i32>().ok().and_then(Pid::from_raw))
            .collect()
    }
}

impl Drop for HelperPidsGuard {
    fn drop(&mut self) {
        for pid in self.helper_pids() {
            let _ = kill_process(pid, Signal::KILL);
        }
    }
}

fn wait_for_usage_event(
    rx: &async_channel::Receiver<AgentEvent>,
    local_id: u64,
    timeout: Duration,
) -> Option<UsageSnapshot> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        match rx.try_recv() {
            Ok(AgentEvent::UsageUpdated {
                local_id: id,
                usage,
            }) if id == local_id => {
                return Some(usage);
            }
            Ok(_) => {}
            Err(_) => thread::sleep(Duration::from_millis(10)),
        }
    }
    None
}

fn wait_until_idle(refresher: &AcpQuotaRefresher, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if !refresher.in_flight.load(Ordering::Acquire) {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    !refresher.in_flight.load(Ordering::Acquire)
}

#[test]
fn quota_probe_with_inherited_stdout_finishes_cache_slot_and_allows_second_refresh()
-> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let mock_agy = dir.path().join("agy");
    let state_file = dir.path().join("calls.txt");
    let pid_file = dir.path().join("helpers.pid");
    let helper_guard = HelperPidsGuard::new(pid_file.clone());

    crate::test_support::write_script(
        &mock_agy,
        r#"#!/bin/sh
calls=0
if [ -f "$STATE_FILE" ]; then
    calls=$(cat "$STATE_FILE")
fi
calls=$((calls + 1))
printf '%s' "$calls" > "$STATE_FILE"
sleep 60 &
printf '%s\n' "$!" >> "$PID_FILE"
if [ "$calls" -eq 1 ]; then
    rem="0.75"
else
    rem="0.50"
fi
printf '{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-5h","window":"5h","remaining_fraction":%s,"reset_time":"2099-01-01T00:00:00Z"}]}]}}}\n' "$rem"
exit 0
"#,
    )?;

    let spec = QuotaProbeSpec {
        provider: ProviderId::Antigravity,
        binary: mock_agy,
        profile: Some(AccountProfile {
            id: String::from("test-inherited-stdout-cache"),
            provider: ProviderId::Antigravity,
            label: String::from("Test"),
            account_hint: None,
            config_dir: Some(dir.path().to_path_buf()),
            is_default: false,
            use_api_key: false,
            ollama: None,
            custom_server: None,
        }),
        extra_env: vec![
            (String::from("STATE_FILE"), state_file.display().to_string()),
            (String::from("PID_FILE"), pid_file.display().to_string()),
        ],
    };

    let cache = QuotaCache::default();
    let t0 = Instant::now();

    let first_start = Instant::now();
    let first = probe_provider_quota_in(&cache, &spec, true, t0)
        .ok_or("expected first quota probe to succeed")?;
    assert!(
        first_start.elapsed() < HUNG_AFTER,
        "first refresh hung on inherited stdout helper: {:?}",
        first_start.elapsed()
    );
    assert_eq!(
        first.windows.first().map(|w| w.used_percent.round()),
        Some(25.0)
    );
    assert_eq!(fs::read_to_string(&state_file)?.trim(), "1");
    let first_pids = helper_guard.helper_pids();
    assert_eq!(first_pids.len(), 1);
    assert!(
        first_pids
            .first()
            .is_some_and(|&pid| test_kill_process(pid).is_ok()),
        "expected first helper to still be alive after cache slot finished"
    );

    let second_start = Instant::now();
    // Past the forced-refresh interval counted from when the first probe really finished, which
    // can be seconds after `t0` on a loaded machine.
    let second =
        probe_provider_quota_in(&cache, &spec, true, Instant::now() + Duration::from_secs(5))
            .ok_or("expected second quota probe to succeed")?;
    assert!(
        second_start.elapsed() < HUNG_AFTER,
        "second refresh hung on inherited stdout helper: {:?}",
        second_start.elapsed()
    );
    assert_eq!(
        second.windows.first().map(|w| w.used_percent.round()),
        Some(50.0)
    );
    assert_eq!(fs::read_to_string(&state_file)?.trim(), "2");
    Ok(())
}

fn assert_helper_running(guard: &HelperPidsGuard) {
    let pids = guard.helper_pids();
    assert_eq!(pids.len(), 1);
    assert!(
        pids.first()
            .is_some_and(|&pid| test_kill_process(pid).is_ok())
    );
}

#[test]
fn acp_quota_refresher_recovers_and_runs_second_refresh_after_inherited_stdout_helper()
-> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let mock_agy = dir.path().join("agy");
    let state_file = dir.path().join("calls.txt");
    let pid_file = dir.path().join("helpers.pid");
    let helper_guard = HelperPidsGuard::new(pid_file.clone());

    crate::test_support::write_script(
        &mock_agy,
        r#"#!/bin/sh
calls=0
if [ -f "$STATE_FILE" ]; then
    calls=$(cat "$STATE_FILE")
fi
calls=$((calls + 1))
printf '%s' "$calls" > "$STATE_FILE"
sleep 60 &
printf '%s\n' "$!" >> "$PID_FILE"
if [ "$calls" -eq 1 ]; then
    printf 'not-valid-json\n'
    exit 1
fi
printf '{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-5h","window":"5h","remaining_fraction":0.40,"reset_time":"2099-01-01T00:00:00Z"}]}]}}}\n'
exit 0
"#,
    )?;

    let launch_spec = SessionLaunchSpec {
        provider: ProviderId::Antigravity,
        binary: mock_agy,
        profile: Some(AccountProfile {
            id: String::from("test-inherited-stdout-refresher"),
            provider: ProviderId::Antigravity,
            label: String::from("Test"),
            account_hint: None,
            config_dir: Some(dir.path().to_path_buf()),
            is_default: false,
            use_api_key: false,
            ollama: None,
            custom_server: None,
        }),
        cwd: dir.path().to_path_buf(),
        resume_remote_id: None,
        initial_model: None,
        initial_config: BTreeMap::new(),
        approval_mode: ApprovalMode::Ask,
        codex_network_access: false,
        oneshot_text: false,
        access: crate::SessionAccess::Interactive,
        extra_env: vec![
            (String::from("STATE_FILE"), state_file.display().to_string()),
            (String::from("PID_FILE"), pid_file.display().to_string()),
        ],
        restore_cwd: None,
        mcp_servers: Vec::new(),
        system_instructions: None,
    };

    let local_id = 77_377;
    let refresher = AcpQuotaRefresher::default();
    let usage = Arc::new(Mutex::new(UsageSnapshot::default()));
    let (event_tx, event_rx) = async_channel::unbounded();

    let first_start = Instant::now();
    refresher.refresh(local_id, &launch_spec, &usage, &event_tx, true);
    let first_usage = wait_for_usage_event(&event_rx, local_id, HUNG_AFTER)
        .ok_or("expected first forced refresh to finish promptly")?;
    assert_eq!(first_usage.quota_windows.len(), 0);
    assert!(
        wait_until_idle(&refresher, HUNG_AFTER),
        "per-session in_flight flag stayed stuck after first refresh"
    );
    assert!(
        first_start.elapsed() < HUNG_AFTER,
        "first refresh took {:?}",
        first_start.elapsed()
    );
    assert_eq!(fs::read_to_string(&state_file)?.trim(), "1");
    assert_helper_running(&helper_guard);

    let second_start = Instant::now();
    refresher.refresh(local_id, &launch_spec, &usage, &event_tx, true);
    let second_usage = wait_for_usage_event(&event_rx, local_id, HUNG_AFTER)
        .ok_or("expected second forced refresh to emit updated quota")?;
    assert!(
        wait_until_idle(&refresher, HUNG_AFTER),
        "per-session in_flight flag stayed stuck after second refresh"
    );
    assert!(
        second_start.elapsed() < HUNG_AFTER,
        "second refresh took {:?}",
        second_start.elapsed()
    );
    assert_eq!(
        second_usage.quota_windows.first().map(|w| w.label.as_str()),
        Some("5h Window")
    );
    assert_eq!(
        second_usage
            .quota_windows
            .first()
            .map(|w| w.used_percent.round()),
        Some(60.0)
    );
    assert_eq!(fs::read_to_string(&state_file)?.trim(), "2");
    Ok(())
}
