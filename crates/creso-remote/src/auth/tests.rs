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
        mgr.redeem_pairing(ip, "WRONG-CODE-0000", Some("Phone")),
        Err(PairFailure::InvalidOrExpired)
    );

    // Correct code succeeds even without dashes and lowercase.
    let compact = challenge.code.replace('-', "").to_lowercase();
    let (device, token) = mgr
        .redeem_pairing(ip, &compact, Some("Pixel 9"))
        .map_err(|err| format!("pair failed: {err:?}"))?;
    assert_eq!(device.label, "Pixel 9");
    assert_eq!(token.len(), 64);

    // Single-use: second redeem must fail.
    assert_eq!(
        mgr.redeem_pairing(ip, &challenge.code, Some("Replay")),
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
    assert!(reloaded.revoke_device(&device.id));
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
            mgr.redeem_pairing(ip, "AAAA-BBBB-CCCC", None),
            Err(PairFailure::InvalidOrExpired)
        );
    }
    assert_eq!(
        mgr.redeem_pairing(ip, "AAAA-BBBB-CCCC", None),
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
