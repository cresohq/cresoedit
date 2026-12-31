use std::error::Error;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use proptest::prelude::*;

use super::{
    ChatLink, Claim, HEADER, LaunchActivation, LaunchRequest, claim, decode, encode, encode_chat,
};

type TestResult = Result<(), Box<dyn Error>>;

fn request(paths: &[&str]) -> LaunchRequest {
    LaunchRequest {
        paths: paths.iter().map(PathBuf::from).collect(),
        ..LaunchRequest::default()
    }
}

fn activation(xdg: Option<&str>, startup_id: Option<&str>) -> LaunchActivation {
    LaunchActivation {
        xdg_activation_token: xdg.map(String::from),
        desktop_startup_id: startup_id.map(String::from),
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

    for (paths, tokens) in [
        (
            vec!["/home/u/a b.txt", "/home/u/proj"],
            activation(None, None),
        ),
        // The bug: the token of a launch from the file manager reaches the running instance.
        (
            vec!["/home/u/a.txt"],
            activation(Some("gnome-shell/Files/1234"), None),
        ),
        (
            vec![],
            activation(Some("kwin-7"), Some("host-1-cresoedit_TIME42")),
        ),
    ] {
        let mut later = request(&paths);
        later.activation = tokens;
        assert!(matches!(claim(&run, &later)?, Claim::Forwarded));
        assert_eq!(received.recv_timeout(Duration::from_secs(60))?, later);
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
    assert_eq!(decode(b"cresoedit-launch 2\n\0\0"), Some(request(&[])));
    assert_eq!(decode(b""), None);
    assert_eq!(decode(b"cresoedit-launch 3\n\0\0/a\0"), None);
    assert_eq!(decode(b"cresoedit-launch 1\n/a\0"), None);
    assert_eq!(decode(b"cresoedit-launch 2\n\0\0/a"), None);
    assert_eq!(decode(b"cresoedit-launch 2\n\0\0/a\0\0"), None);
}

#[test]
fn the_current_version_carries_the_activation_tokens_before_the_paths() {
    let mut expected = request(&["/a", "/b c"]);
    expected.activation = activation(Some("tok"), Some("id_TIME5"));
    assert_eq!(
        decode(b"cresoedit-launch 2\ntok\0id_TIME5\0/a\0/b c\0"),
        Some(expected)
    );
    let mut startup_only = request(&["/a"]);
    startup_only.activation = activation(None, Some("id"));
    assert_eq!(
        decode(b"cresoedit-launch 2\n\0id\0/a\0"),
        Some(startup_only)
    );
    // Without both token records, or with a token that is not UTF-8.
    assert_eq!(decode(HEADER), None);
    assert_eq!(decode(b"cresoedit-launch 2\ntok\0"), None);
    assert_eq!(decode(b"cresoedit-launch 2\n\xff\0\0"), None);
    assert_eq!(decode(b"cresoedit-launch 2\n\0\0relative\0"), None);
}

proptest! {
    #[test]
    fn every_request_survives_the_wire(
        names in proptest::collection::vec(proptest::collection::vec(1_u8..=255, 1..40), 0..6),
        xdg in proptest::option::of("[^\\x00]{1,40}"),
        startup_id in proptest::option::of("[^\\x00]{1,40}"),
    ) {
        let paths = names
            .into_iter()
            .map(|mut name| {
                name.insert(0, b'/');
                PathBuf::from(OsString::from_vec(name))
            })
            .collect();
        let request = LaunchRequest {
            paths,
            chat: None,
            activation: LaunchActivation { xdg_activation_token: xdg, desktop_startup_id: startup_id },
        };
        prop_assert_eq!(decode(&encode(&request)), Some(request));
    }
}

#[test]
fn a_chat_survives_the_wire() {
    let link = ChatLink {
        project: "/home/u/app".into(),
        chat_id: "chat-1".into(),
    };
    let asked = LaunchRequest {
        chat: Some(link.clone()),
        activation: activation(Some("token"), None),
        paths: vec!["/home/u/a.txt".into()],
    };
    assert_eq!(decode(&encode_chat(&asked, &link)), Some(asked));
}
