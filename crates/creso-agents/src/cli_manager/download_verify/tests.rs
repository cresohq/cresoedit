use std::error::Error;
use std::fs;

use super::{VerifyError, verify_file_or_delete, verify_sha256, verify_sri_sha512};

const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
const ABC_SHA512_SRI: &str = "sha512-3a81oZNherrMQXNJriBBMRLm+k6JqX6iCp7u5ktV05ohkpkqJ0/BqDa6PCOj/uu9RU1EI2Q86A4qmslPpUyknw==";
const ABD_SHA512_SRI: &str = "sha512-GphAwnpc8i2rBgzdioPaKw+8sa61LU+dOJS2OQg+IFpas/avrushuOmbXg/pPar6q+7ydNpdbq3MnbNuW29kxA==";

#[test]
fn sha256_accepts_a_matching_hash_in_any_case() {
    assert!(verify_sha256(&b"abc"[..], Some(ABC_SHA256)).is_ok());
    assert!(verify_sha256(&b"abc"[..], Some(&ABC_SHA256.to_ascii_uppercase())).is_ok());
}

#[test]
fn sha256_rejects_a_different_file() {
    let err = verify_sha256(&b"abd"[..], Some(ABC_SHA256));
    assert!(matches!(err, Err(VerifyError::Mismatch { .. })), "{err:?}");
}

#[test]
fn sha256_rejects_a_missing_or_malformed_hash() {
    assert!(matches!(
        verify_sha256(&b"abc"[..], None),
        Err(VerifyError::MissingHash(_))
    ));
    assert!(matches!(
        verify_sha256(&b"abc"[..], Some("  ")),
        Err(VerifyError::MissingHash(_))
    ));
    assert!(matches!(
        verify_sha256(&b"abc"[..], Some("zz")),
        Err(VerifyError::MalformedHash(_))
    ));
    // Valid hex, but too short for SHA-256.
    assert!(matches!(
        verify_sha256(&b"abc"[..], Some("ba7816bf")),
        Err(VerifyError::MalformedHash(_))
    ));
}

#[test]
fn sri_accepts_a_matching_sha512_entry() {
    assert!(verify_sri_sha512(&b"abc"[..], Some(ABC_SHA512_SRI)).is_ok());
    let with_options = format!("{ABC_SHA512_SRI}?foo");
    assert!(verify_sri_sha512(&b"abc"[..], Some(&with_options)).is_ok());
}

#[test]
fn sri_accepts_any_of_several_sha512_entries_and_ignores_other_algorithms() {
    let multi = format!("sha1-qZk+NkcGgWq6PiVxeFDCbJzQ2J0= {ABD_SHA512_SRI} {ABC_SHA512_SRI}");
    assert!(verify_sri_sha512(&b"abc"[..], Some(&multi)).is_ok());
}

#[test]
fn sri_rejects_a_different_file() {
    let err = verify_sri_sha512(&b"abc"[..], Some(ABD_SHA512_SRI));
    assert!(matches!(err, Err(VerifyError::Mismatch { .. })), "{err:?}");
}

#[test]
fn sri_rejects_missing_weak_or_malformed_integrity() {
    assert!(matches!(
        verify_sri_sha512(&b"abc"[..], None),
        Err(VerifyError::MissingHash(_))
    ));
    // Only a sha1 entry: not trusted.
    assert!(matches!(
        verify_sri_sha512(&b"abc"[..], Some("sha1-qZk+NkcGgWq6PiVxeFDCbJzQ2J0=")),
        Err(VerifyError::MissingHash(_))
    ));
    assert!(matches!(
        verify_sri_sha512(&b"abc"[..], Some("sha512-!!!")),
        Err(VerifyError::MalformedHash(_))
    ));
    assert!(matches!(
        verify_sri_sha512(&b"abc"[..], Some("sha512-YWJj")),
        Err(VerifyError::MalformedHash(_))
    ));
}

#[test]
fn a_rejected_file_is_deleted_and_an_accepted_one_kept() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let good = dir.path().join("good.tgz");
    fs::write(&good, b"abc")?;
    verify_file_or_delete(&good, |file| verify_sha256(file, Some(ABC_SHA256)))?;
    assert!(good.is_file());

    let bad = dir.path().join("bad.tgz");
    fs::write(&bad, b"abd")?;
    let err = verify_file_or_delete(&bad, |file| verify_sha256(file, Some(ABC_SHA256)))
        .err()
        .ok_or("a mismatching file must be rejected")?;
    assert!(err.contains("bad.tgz"), "{err}");
    assert!(err.contains("SHA-256 mismatch"), "{err}");
    assert!(!bad.exists());
    Ok(())
}
