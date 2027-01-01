use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};

use super::{AuthManager, PairFailure, RATE_LIMIT_WINDOW};

#[test]
fn pairing_issues_verifiable_token_and_persists_hash_only() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("remote-devices.json");
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);

    let mut mgr = AuthManager::load_or_empty(path.clone());
    let challenge = mgr.start_pairing()?;
    assert_eq!(challenge.code.len(), 14);

    // Wrong code fails.
    assert_eq!(
        mgr.redeem_pairing(ip, "WRONG-CODE-0000", Some("Phone"), None),
        Err(PairFailure::InvalidOrExpired)
    );

    // Correct code succeeds even without dashes and lowercase.
    let compact = challenge.code.replace('-', "").to_lowercase();
    let (device, token) = mgr
        .redeem_pairing(ip, &compact, Some("Pixel 9"), None)
        .map_err(|err| format!("pair failed: {err:?}"))?;
    assert_eq!(device.label, "Pixel 9");
    assert_eq!(token.len(), 64);

    // Single-use: second redeem must fail.
    assert_eq!(
        mgr.redeem_pairing(ip, &challenge.code, Some("Replay"), None),
        Err(PairFailure::InvalidOrExpired)
    );

    // Raw token must never appear on disk.
    let disk = std::fs::read_to_string(&path)?;
    assert!(!disk.contains(&token));

    // Reloading from disk still authenticates the token.
    let mut reloaded = AuthManager::load_or_empty(path);
    let auth = reloaded
        .verify_token(&token)
        .ok_or("reloaded token should verify")?;
    assert_eq!(auth.id, device.id);
    assert_eq!(auth.label, "Pixel 9");

    // Revocation invalidates the token.
    assert!(reloaded.has_device(&device.id));
    assert!(reloaded.revoke_device(&device.id)?);
    assert!(!reloaded.has_device(&device.id));
    assert!(reloaded.verify_token(&token).is_none());
    Ok(())
}

#[test]
fn pairing_rate_limits_repeated_attempts() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("remote-devices.json");
    let ip = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50));

    let mut mgr = AuthManager::load_or_empty(path);
    let _ = mgr.start_pairing()?;
    for _ in 0..8 {
        assert_eq!(
            mgr.redeem_pairing(ip, "AAAA-BBBB-CCCC", None::<&str>, None),
            Err(PairFailure::InvalidOrExpired)
        );
    }
    assert_eq!(
        mgr.redeem_pairing(ip, "AAAA-BBBB-CCCC", None::<&str>, None),
        Err(PairFailure::RateLimited)
    );
    Ok(())
}

#[test]
fn rate_limit_entries_are_dropped_after_the_window() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let mut mgr = AuthManager::load_or_empty(dir.path().join("remote-devices.json"));
    let start = Instant::now();
    for n in 0..1000_u16 {
        let ip = IpAddr::V6(Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, n));
        assert!(mgr.check_rate_limit_at(ip, start));
    }
    assert_eq!(mgr.rate_limit.len(), 1000);

    // Still inside the window: nothing is forgotten.
    let local = IpAddr::V4(Ipv4Addr::LOCALHOST);
    assert!(mgr.check_rate_limit_at(local, start + RATE_LIMIT_WINDOW));
    assert_eq!(mgr.rate_limit.len(), 1001);

    let later = start + RATE_LIMIT_WINDOW + Duration::from_secs(1);
    assert!(mgr.check_rate_limit_at(local, later));
    assert_eq!(mgr.rate_limit.len(), 1);
    assert_eq!(
        mgr.rate_limit
            .get(&local)
            .map(std::collections::VecDeque::len),
        Some(2)
    );
    Ok(())
}

#[test]
fn reload_devices_picks_up_devices_paired_by_another_process()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let store = dir.path().join("remote-devices.json");
    let mut standby = AuthManager::load_or_empty(store.clone());
    let mut server = AuthManager::load_or_empty(store);
    let code = server.start_pairing()?.code;
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let (_, token) = server
        .redeem_pairing(ip, &code, Some("Phone"), None)
        .map_err(|err| format!("{err:?}"))?;

    assert!(standby.verify_token(&token).is_none());
    standby.reload_devices();
    assert!(standby.verify_token(&token).is_some());
    assert_eq!(standby.list_devices().len(), 1);
    Ok(())
}

#[test]
fn reload_devices_keeps_known_devices_when_the_file_is_unreadable()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let store = dir.path().join("remote-devices.json");
    let mut mgr = AuthManager::load_or_empty(store.clone());
    let code = mgr.start_pairing()?.code;
    let (device, token) = mgr
        .redeem_pairing(IpAddr::V4(Ipv4Addr::LOCALHOST), &code, Some("Phone"), None)
        .map_err(|err| format!("{err:?}"))?;

    std::fs::write(&store, br#"{"schema_version": 99, "devices": []}"#)?;
    mgr.reload_devices();
    assert!(mgr.verify_token(&token).is_some());

    std::fs::remove_file(&store)?;
    mgr.reload_devices();
    assert!(!mgr.has_device(&device.id));
    Ok(())
}

#[test]
fn a_damaged_device_list_is_kept_beside_the_new_one() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("remote-devices.json");
    std::fs::write(&path, "{ damaged")?;

    let mut mgr = AuthManager::load_or_empty(path.clone());
    let challenge = mgr.start_pairing()?;
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    mgr.redeem_pairing(ip, &challenge.code, None::<&str>, None)
        .map_err(|err| format!("pair failed: {err:?}"))?;

    assert!(std::fs::read_to_string(&path)?.contains("schema"));
    let kept = dir.path().join("remote-devices.unreadable.json");
    assert_eq!(std::fs::read_to_string(kept)?, "{ damaged");
    Ok(())
}

#[test]
fn an_expired_code_pairs_nobody() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let mut mgr = AuthManager::load_or_empty(dir.path().join("remote-devices.json"));
    let code = mgr.start_pairing()?.code;
    assert!(mgr.active_pairing().is_some());
    mgr.active_pairing
        .as_mut()
        .ok_or("no active pairing")?
        .expires_at = Instant::now();

    assert!(mgr.active_pairing().is_none());
    assert_eq!(
        mgr.redeem_pairing(IpAddr::V4(Ipv4Addr::LOCALHOST), &code, Some("Late"), None),
        Err(PairFailure::InvalidOrExpired)
    );
    assert_eq!(mgr.list_devices(), []);
    Ok(())
}

#[test]
fn a_removal_that_cannot_be_saved_is_an_error_and_ends_the_access()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("remote-devices.json");
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let mut mgr = AuthManager::load_or_empty(path.clone());
    let mut pair = || -> Result<_, Box<dyn std::error::Error>> {
        let code = mgr.start_pairing()?.code;
        let paired = mgr.redeem_pairing(ip, &code, Some("Phone"), None);
        Ok(paired.map_err(|err| format!("pair failed: {err:?}"))?)
    };
    let ((first, token), (_, other)) = (pair()?, pair()?);
    // A folder cannot be replaced by a file.
    std::fs::remove_file(&path)?;
    std::fs::create_dir(&path)?;
    assert!(mgr.revoke_device(&first.id).is_err());
    assert!(mgr.verify_token(&token).is_none());
    assert!(mgr.revoke_all().is_err());
    assert!(mgr.verify_token(&other).is_none());
    Ok(())
}

#[test]
fn removing_all_devices_lasts_and_ends_the_pairing() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("remote-devices.json");
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let mut mgr = AuthManager::load_or_empty(path.clone());
    let code = mgr.start_pairing()?.code;
    let (_, token) = mgr
        .redeem_pairing(ip, &code, Some("Phone"), None)
        .map_err(|err| format!("pair failed: {err:?}"))?;
    let open = mgr.start_pairing()?.code;

    assert!(mgr.revoke_all()?);
    assert!(mgr.verify_token(&token).is_none());
    assert_eq!(
        mgr.redeem_pairing(ip, &open, Some("Late"), None),
        Err(PairFailure::InvalidOrExpired)
    );
    // The app may start again right after.
    let mut reloaded = AuthManager::load_or_empty(path);
    assert!(reloaded.verify_token(&token).is_none());
    assert!(!reloaded.revoke_all()?, "nothing is left to remove");
    Ok(())
}
