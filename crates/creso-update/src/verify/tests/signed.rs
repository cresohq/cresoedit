//! Signed downloads of the Windows setup program, served by the local test server and signed
//! with throwaway keys.

use super::{Routes, TestResult, agent, serve, sha256_hex};
use crate::UpdateError;
use crate::release::{Asset, Package};
use crate::signature::tests::{public_line, sign, throwaway_key};
use crate::signature::trusted_comment;
use crate::verify::fetch_verified_with;

const SETUP: &str = "cresoedit-2.3.0-windows-x86_64-setup.exe";

fn setup_bytes() -> Vec<u8> {
    let mut bytes = b"MZ".to_vec();
    bytes.extend((0..=255_u8).cycle().take(50_000));
    bytes
}

/// What the server sends: the setup program, its checksum file, and its signature (`None`:
/// the signature is missing).
struct Served {
    body: Vec<u8>,
    checksum_of: Vec<u8>,
    signature: Option<String>,
}

/// Runs one signed download with `key` pinned and returns the result and whether the file is
/// still there.
fn run(
    served: Served,
    key: Option<&str>,
) -> Result<(Result<(), UpdateError>, bool), Box<dyn std::error::Error>> {
    let mut routes = Routes::new();
    let checksum = format!("{}  {SETUP}\n", sha256_hex(&served.checksum_of));
    routes.insert("/setup.exe.sha256", (200, checksum.into_bytes()));
    match served.signature {
        Some(signature) => routes.insert("/setup.exe.minisig", (200, signature.into_bytes())),
        None => routes.insert("/setup.exe.minisig", (404, Vec::new())),
    };
    let size = served.body.len() as u64;
    routes.insert("/setup.exe", (200, served.body));
    let (base, _server) = serve(routes, 3)?;
    let package = Package {
        asset: Asset {
            name: SETUP.to_owned(),
            url: format!("{base}/setup.exe"),
            size,
        },
        checksum_url: format!("{base}/setup.exe.sha256"),
        signature_url: Some(format!("{base}/setup.exe.minisig")),
    };
    let dir = tempfile::tempdir()?;
    let dest = dir.path().join(SETUP);
    let result = fetch_verified_with(&agent(), &package, &dest, key);
    Ok((result, dest.exists()))
}

#[test]
fn a_setup_signed_by_the_pinned_key_is_kept() -> TestResult {
    let key = throwaway_key()?;
    let bytes = setup_bytes();
    let signature = sign(&key, &bytes, &trusted_comment(SETUP))?;
    let served = Served {
        checksum_of: bytes.clone(),
        body: bytes,
        signature: Some(signature),
    };
    let (result, kept) = run(served, Some(&public_line(&key)))?;
    result?;
    assert!(kept);
    Ok(())
}

#[test]
fn a_setup_signed_by_another_key_is_removed() -> TestResult {
    let pinned = throwaway_key()?;
    let other = throwaway_key()?;
    let bytes = setup_bytes();
    let served = Served {
        checksum_of: bytes.clone(),
        signature: Some(sign(&other, &bytes, &trusted_comment(SETUP))?),
        body: bytes,
    };
    let (result, kept) = run(served, Some(&public_line(&pinned)))?;
    assert!(
        matches!(result, Err(UpdateError::Signature(_))),
        "{result:?}"
    );
    assert!(!kept);
    Ok(())
}

/// A server that swaps the program and publishes a matching checksum still fails: the
/// signature covers the original bytes.
#[test]
fn a_replaced_setup_with_a_matching_checksum_is_removed() -> TestResult {
    let key = throwaway_key()?;
    let genuine = setup_bytes();
    let signature = sign(&key, &genuine, &trusted_comment(SETUP))?;
    let mut tampered = genuine;
    tampered.extend_from_slice(b"appended payload");
    let served = Served {
        checksum_of: tampered.clone(),
        body: tampered,
        signature: Some(signature),
    };
    let (result, kept) = run(served, Some(&public_line(&key)))?;
    assert!(
        matches!(result, Err(UpdateError::Signature(_))),
        "{result:?}"
    );
    assert!(!kept);
    Ok(())
}

/// An older, genuinely signed setup program offered under a newer name is refused.
#[test]
fn a_signed_older_setup_under_the_new_name_is_removed() -> TestResult {
    let key = throwaway_key()?;
    let older = setup_bytes();
    let signature = sign(
        &key,
        &older,
        &trusted_comment("cresoedit-2.2.0-windows-x86_64-setup.exe"),
    )?;
    let served = Served {
        checksum_of: older.clone(),
        body: older,
        signature: Some(signature),
    };
    let (result, kept) = run(served, Some(&public_line(&key)))?;
    assert!(
        matches!(result, Err(UpdateError::Signature(_))),
        "{result:?}"
    );
    assert!(!kept);
    Ok(())
}

#[test]
fn a_missing_signature_or_key_stops_before_the_download() -> TestResult {
    let key = throwaway_key()?;
    let bytes = setup_bytes();
    let served = Served {
        checksum_of: bytes.clone(),
        body: bytes.clone(),
        signature: None,
    };
    let (result, kept) = run(served, Some(&public_line(&key)))?;
    assert!(matches!(result, Err(UpdateError::Http(_))), "{result:?}");
    assert!(!kept);

    let served = Served {
        checksum_of: bytes.clone(),
        signature: Some(sign(&key, &bytes, &trusted_comment(SETUP))?),
        body: bytes,
    };
    let (result, kept) = run(served, None)?;
    assert!(
        matches!(result, Err(UpdateError::Signature(_))),
        "{result:?}"
    );
    assert!(!kept);
    Ok(())
}
