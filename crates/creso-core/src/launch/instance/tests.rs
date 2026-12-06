use std::error::Error;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use proptest::prelude::*;

use super::{Claim, HEADER, LaunchRequest, claim, decode, encode};

type TestResult = Result<(), Box<dyn Error>>;

fn request(paths: &[&str]) -> LaunchRequest {
    LaunchRequest {
        paths: paths.iter().map(PathBuf::from).collect(),
    }
}

#[test]
fn the_first_process_is_the_instance_and_later_ones_hand_over() -> TestResult {
    let dir = tempfile::tempdir()?;
    let run = dir.path().join("run");
    let Claim::Primary(listener) = claim(&run, &request(&["/first"]))? else {
        return Err("the first claim must be the instance".into());
    };
    let (sender, received) = mpsc::channel();
    listener.serve(move |request| {
        let _ = sender.send(request);
    })?;

    for paths in [vec!["/home/u/a b.txt", "/home/u/proj"], vec![]] {
        let later = request(&paths);
        assert!(matches!(claim(&run, &later)?, Claim::Forwarded));
        assert_eq!(received.recv_timeout(Duration::from_secs(5))?, later);
    }
    Ok(())
}

#[test]
fn a_socket_left_by_an_instance_that_ended_is_replaced() -> TestResult {
    let dir = tempfile::tempdir()?;
    {
        let Claim::Primary(_listener) = claim(dir.path(), &request(&[]))? else {
            return Err("the first claim must be the instance".into());
        };
        // Dropped here without serving: the lock is free, the socket file stays.
    }
    assert!(dir.path().join("instance.sock").exists());
    assert!(matches!(
        claim(dir.path(), &request(&[]))?,
        Claim::Primary(_)
    ));
    Ok(())
}

#[test]
fn the_directory_is_private_to_the_user() -> TestResult {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir()?;
    let run = dir.path().join("run");
    let _claim = claim(&run, &request(&[]))?;
    assert_eq!(std::fs::metadata(&run)?.permissions().mode() & 0o777, 0o700);
    Ok(())
}

#[test]
fn requests_of_another_version_or_with_relative_paths_are_ignored() {
    assert_eq!(decode(HEADER), Some(request(&[])));
    assert_eq!(decode(b""), None);
    assert_eq!(decode(b"cresoedit-launch 2\n/a\0"), None);
    assert_eq!(decode(b"cresoedit-launch 1\n/a"), None);
    assert_eq!(decode(b"cresoedit-launch 1\nrelative\0"), None);
    assert_eq!(decode(b"cresoedit-launch 1\n/a\0\0"), None);
    assert_eq!(
        decode(b"cresoedit-launch 1\n/a\0/b c\0"),
        Some(request(&["/a", "/b c"]))
    );
}

proptest! {
    #[test]
    fn every_request_survives_the_wire(
        names in proptest::collection::vec(proptest::collection::vec(1_u8..=255, 1..40), 0..6)
    ) {
        let paths = names
            .into_iter()
            .map(|mut name| {
                name.insert(0, b'/');
                PathBuf::from(OsString::from_vec(name))
            })
            .collect();
        let request = LaunchRequest { paths };
        prop_assert_eq!(decode(&encode(&request)), Some(request));
    }
}
