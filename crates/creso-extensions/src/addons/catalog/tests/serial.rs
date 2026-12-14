//! Rollback protection: a catalog older than the newest one accepted before is refused.

use std::error::Error;
use std::path::Path;

use serde_json::{Value, json};
use tempfile::tempdir;

use super::super::{AddonError, Release, accept, serial};
use super::{MAC, release, signed_catalog};

fn payload(serial: Option<u64>, version: &str) -> Value {
    let mut payload = json!({
        "schema": 1,
        "releases": [release("creso.language-rust", version, &"ab".repeat(32))],
    });
    if let (Some(serial), Some(object)) = (serial, payload.as_object_mut()) {
        object.insert("serial".into(), json!(serial));
    }
    payload
}

fn fetch(payload: &Value, path: &Path) -> Result<Vec<Release>, AddonError> {
    let (signed, public_key) = signed_catalog(&payload.to_string())?;
    accept(&serde_json::to_vec(&signed)?, public_key, MAC, path)
}

fn versions(releases: &[Release]) -> Vec<String> {
    releases
        .iter()
        .map(|release| release.manifest.version.to_string())
        .collect()
}

#[test]
fn accepts_newer_and_equal_serials_and_remembers_the_highest() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = serial::path(&dir.path().join("addons"));
    assert_eq!(serial::read(&path)?, 0);
    assert_eq!(
        versions(&fetch(&payload(Some(3), "1.0.0"), &path)?),
        ["1.0.0"]
    );
    assert_eq!(serial::read(&path)?, 3);
    assert_eq!(std::fs::read_to_string(&path)?, "3\n");
    // The same catalog fetched again is fine.
    assert_eq!(
        versions(&fetch(&payload(Some(3), "1.0.0"), &path)?),
        ["1.0.0"]
    );
    assert_eq!(
        versions(&fetch(&payload(Some(7), "1.1.0"), &path)?),
        ["1.1.0"]
    );
    assert_eq!(serial::read(&path)?, 7);
    Ok(())
}

/// Regression test for #227: an old, validly signed catalog was accepted after a newer one.
#[test]
fn rejects_an_older_signed_catalog_after_a_newer_one() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = serial::path(dir.path());
    fetch(&payload(Some(5), "1.1.0"), &path)?;
    assert!(matches!(
        fetch(&payload(Some(4), "1.0.0"), &path),
        Err(AddonError::OutdatedCatalog {
            serial: 4,
            accepted: 5
        })
    ));
    // A catalog signed before serials existed is older than any catalog that has one.
    assert!(matches!(
        fetch(&payload(None, "1.0.0"), &path),
        Err(AddonError::OutdatedCatalog {
            serial: 0,
            accepted: 5
        })
    ));
    assert_eq!(serial::read(&path)?, 5);
    Ok(())
}

#[test]
fn catalogs_without_a_serial_stay_readable() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = serial::path(dir.path());
    assert_eq!(versions(&fetch(&payload(None, "1.0.0"), &path)?), ["1.0.0"]);
    // Nothing newer was seen, so nothing needs to be written.
    assert!(!path.exists());
    assert_eq!(
        versions(&fetch(&payload(Some(1), "1.1.0"), &path)?),
        ["1.1.0"]
    );
    assert_eq!(serial::read(&path)?, 1);
    Ok(())
}

#[test]
fn an_unreadable_serial_counts_as_none_and_is_replaced() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = serial::path(dir.path());
    for garbage in ["", "-1\n", "twelve", &"9".repeat(40)] {
        std::fs::write(&path, garbage)?;
        assert_eq!(serial::read(&path)?, 0, "{garbage:?}");
    }
    fetch(&payload(Some(2), "1.0.0"), &path)?;
    assert_eq!(serial::read(&path)?, 2);
    Ok(())
}

/// Regression test for #376: a fetch of an older catalog that overlaps the acceptance of a
/// newer one must not check against the serial seen before and then overwrite the newer one.
#[test]
fn an_overlapping_older_fetch_waits_for_the_newer_one_and_is_refused() -> Result<(), Box<dyn Error>>
{
    let dir = tempdir()?;
    let path = serial::path(dir.path());
    fetch(&payload(Some(3), "1.0.0"), &path)?;
    // Plays the newer fetch that is still between reading and recording the serial.
    let held = serial::lock(&path)?;
    let older = std::thread::spawn({
        let path = path.clone();
        move || fetch(&payload(Some(4), "1.0.1"), &path)
    });
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(
        !older.is_finished(),
        "the older fetch must wait for the lock"
    );
    serial::record(&path, 5)?;
    drop(held);
    let result = older.join().map_err(|_| "the older fetch panicked")?;
    assert!(matches!(
        result,
        Err(AddonError::OutdatedCatalog {
            serial: 4,
            accepted: 5
        })
    ));
    assert_eq!(serial::read(&path)?, 5);
    Ok(())
}

#[test]
fn concurrent_fetches_keep_the_highest_serial() -> Result<(), Box<dyn Error>> {
    for _ in 0..10 {
        let dir = tempdir()?;
        let path = serial::path(dir.path());
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let fetches: Vec<_> = (1..=8_u64)
            .map(|serial| {
                let (path, barrier) = (path.clone(), barrier.clone());
                std::thread::spawn(move || {
                    barrier.wait();
                    fetch(&payload(Some(serial), "1.0.0"), &path)
                })
            })
            .collect();
        for fetch in fetches {
            match fetch.join().map_err(|_| "a fetch panicked")? {
                Ok(_) | Err(AddonError::OutdatedCatalog { .. }) => {}
                Err(error) => return Err(error.into()),
            }
        }
        assert_eq!(serial::read(&path)?, 8);
    }
    Ok(())
}
