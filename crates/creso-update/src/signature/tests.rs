//! Signature checks with throwaway keys made for each test.

use std::error::Error;
use std::fs;

use minisign::{KeyAlgorithm, KeyPair};

use super::*;

type TestResult = Result<(), Box<dyn Error>>;

const NAME: &str = "cresoedit-2.3.0-windows-x86_64-setup.exe";

/// A new key pair that exists only for one test.
pub(crate) fn throwaway_key() -> Result<KeyPair, Box<dyn Error>> {
    Ok(KeyPair::generate_unencrypted_keypair(
        KeyAlgorithm::Ed25519,
    )?)
}

/// The base64 public key line of `key`, as [`WINDOWS_RELEASE_KEY`] would hold it.
pub(crate) fn public_line(key: &KeyPair) -> String {
    key.pk.to_base64()
}

/// A `.minisig` file for `bytes`, signed by `key` with `comment` as the trusted comment.
pub(crate) fn sign(key: &KeyPair, bytes: &[u8], comment: &str) -> Result<String, Box<dyn Error>> {
    let signature = minisign::sign(Some(&key.pk), &key.sk, bytes, Some(comment), None)?;
    Ok(signature.to_string())
}

fn signed_file(dir: &Path, key: &KeyPair) -> Result<(std::path::PathBuf, String), Box<dyn Error>> {
    let path = dir.join(NAME);
    let bytes = b"MZ setup program with a payload".repeat(1000);
    fs::write(&path, &bytes)?;
    Ok((path, sign(key, &bytes, &trusted_comment(NAME))?))
}

#[test]
fn a_file_signed_by_the_pinned_key_for_its_name_passes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let key = throwaway_key()?;
    let (path, signature) = signed_file(dir.path(), &key)?;
    verify_file(&path, &signature, &public_line(&key), NAME)?;
    Ok(())
}

#[test]
fn a_changed_byte_fails() -> TestResult {
    let dir = tempfile::tempdir()?;
    let key = throwaway_key()?;
    let (path, signature) = signed_file(dir.path(), &key)?;
    let mut bytes = fs::read(&path)?;
    if let Some(byte) = bytes.get_mut(1234) {
        *byte ^= 1;
    }
    fs::write(&path, &bytes)?;
    let result = verify_file(&path, &signature, &public_line(&key), NAME);
    assert!(
        matches!(result, Err(UpdateError::Signature(_))),
        "{result:?}"
    );
    Ok(())
}

#[test]
fn a_signature_by_another_key_fails() -> TestResult {
    let dir = tempfile::tempdir()?;
    let pinned = throwaway_key()?;
    let attacker = throwaway_key()?;
    let (path, signature) = signed_file(dir.path(), &attacker)?;
    let result = verify_file(&path, &signature, &public_line(&pinned), NAME);
    assert!(
        matches!(result, Err(UpdateError::Signature(_))),
        "{result:?}"
    );
    Ok(())
}

#[test]
fn a_valid_signature_for_another_file_or_version_fails() -> TestResult {
    let dir = tempfile::tempdir()?;
    let key = throwaway_key()?;
    let path = dir.path().join(NAME);
    let bytes = b"an older but genuinely signed setup".to_vec();
    fs::write(&path, &bytes)?;
    let older = sign(
        &key,
        &bytes,
        &trusted_comment("cresoedit-2.2.0-windows-x86_64-setup.exe"),
    )?;
    let result = verify_file(&path, &older, &public_line(&key), NAME);
    assert!(
        matches!(&result, Err(UpdateError::Signature(reason)) if reason.contains("another file")),
        "{result:?}"
    );
    Ok(())
}

#[test]
fn an_edited_trusted_comment_fails() -> TestResult {
    let dir = tempfile::tempdir()?;
    let key = throwaway_key()?;
    let path = dir.path().join(NAME);
    let bytes = b"setup".to_vec();
    fs::write(&path, &bytes)?;
    let other = sign(
        &key,
        &bytes,
        &trusted_comment("cresoedit-2.2.0-windows-x86_64-setup.exe"),
    )?;
    // The comment line is covered by the global signature: rewriting it breaks the signature.
    let forged = other.replace("2.2.0", "2.3.0");
    let result = verify_file(&path, &forged, &public_line(&key), NAME);
    assert!(
        matches!(&result, Err(UpdateError::Signature(reason)) if !reason.contains("another file")),
        "{result:?}"
    );
    Ok(())
}

#[test]
fn garbage_signatures_and_keys_fail_without_panicking() -> TestResult {
    let dir = tempfile::tempdir()?;
    let key = throwaway_key()?;
    let (path, signature) = signed_file(dir.path(), &key)?;
    let half = signature.get(..signature.len() / 2).unwrap_or_default();
    for bad in ["", "untrusted comment: x\nnot base64\n", half] {
        let result = verify_file(&path, bad, &public_line(&key), NAME);
        assert!(
            matches!(result, Err(UpdateError::Signature(_))),
            "{result:?}"
        );
    }
    let result = verify_file(&path, &signature, "RWQ-not-a-key", NAME);
    assert!(
        matches!(result, Err(UpdateError::Signature(_))),
        "{result:?}"
    );
    Ok(())
}

#[test]
fn the_pinned_release_key_is_valid_and_turns_updates_on() -> TestResult {
    let key = WINDOWS_RELEASE_KEY.ok_or("no release key is pinned")?;
    minisign_verify::PublicKey::from_base64(key)?;
    assert!(windows_updates_enabled());

    // A setup program signed by anyone else stays refused.
    let dir = tempfile::tempdir()?;
    let (path, signature) = signed_file(dir.path(), &throwaway_key()?)?;
    let result = verify_file(&path, &signature, key, NAME);
    assert!(
        matches!(result, Err(UpdateError::Signature(_))),
        "{result:?}"
    );
    Ok(())
}
