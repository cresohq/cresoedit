use std::error::Error;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use proptest::prelude::*;

use super::{
    ACK, ChatLink, Claim, HEADER, HEADER_V1, LaunchActivation, LaunchRequest, claim, decode,
    encode, encode_chat, encode_v1, forward,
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
    assert_eq!(decode(HEADER_V1), Some(request(&[])));
    assert_eq!(decode(b"cresoedit-launch 2\n\0\0"), Some(request(&[])));
    assert_eq!(decode(b""), None);
    assert_eq!(decode(b"cresoedit-launch 3\n\0\0/a\0"), None);
    assert_eq!(decode(b"cresoedit-launch 1\n/a"), None);
    assert_eq!(decode(b"cresoedit-launch 1\nrelative\0"), None);
    assert_eq!(decode(b"cresoedit-launch 1\n/a\0\0"), None);
    assert_eq!(
        decode(b"cresoedit-launch 1\n/a\0/b c\0"),
        Some(request(&["/a", "/b c"]))
    );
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

#[test]
fn the_older_version_carries_only_the_paths() {
    let mut sent = request(&["/a"]);
    sent.activation = activation(Some("tok"), Some("id"));
    assert_eq!(encode_v1(&sent), b"cresoedit-launch 1\n/a\0");
    assert_eq!(decode(&encode_v1(&sent)), Some(request(&["/a"])));
}

#[test]
fn an_instance_of_an_older_version_still_gets_the_paths() -> TestResult {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;

    let dir = tempfile::tempdir()?;
    let socket = dir.path().join("instance.sock");
    let listener = UnixListener::bind(&socket)?;
    // Answers like CresoEdit before version 2: nothing for a version it does not know.
    let old_instance = std::thread::spawn(move || -> std::io::Result<Vec<Vec<u8>>> {
        let mut received = Vec::new();
        for stream in listener.incoming().take(2) {
            let mut stream = stream?;
            let mut bytes = Vec::new();
            stream.read_to_end(&mut bytes)?;
            if bytes.starts_with(HEADER_V1) {
                stream.write_all(ACK)?;
            }
            received.push(bytes);
        }
        Ok(received)
    });

    let mut sent = request(&["/home/u/a.txt"]);
    sent.activation = activation(Some("tok"), None);
    forward(&socket, &sent)?;
    let received = old_instance
        .join()
        .map_err(|_| "the old instance panicked")??;
    assert_eq!(received, vec![encode(&sent), encode_v1(&sent)]);
    Ok(())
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

/// The chat survives the way to the running instance, and an older one still opens its project.
#[test]
fn a_chat_is_handed_over() -> TestResult {
    use std::io::{Read as _, Write as _};
    use std::os::unix::net::UnixListener;

    let link = ChatLink {
        project: "/home/u/app".into(),
        chat_id: "chat-1".into(),
    };
    let asked = LaunchRequest {
        chat: Some(link.clone()),
        activation: activation(Some("token"), None),
        paths: Vec::new(),
    };
    assert_eq!(decode(&encode_chat(&asked, &link)), Some(asked.clone()));

    let dir = tempfile::tempdir()?;
    let socket = dir.path().join("instance.sock");
    let older = UnixListener::bind(&socket)?;
    let heard = std::thread::spawn(move || -> std::io::Result<Option<LaunchRequest>> {
        for stream in older.incoming() {
            let (mut stream, mut bytes) = (stream?, Vec::new());
            stream.read_to_end(&mut bytes)?;
            if bytes.starts_with(HEADER) {
                stream.write_all(ACK)?;
                return Ok(decode(&bytes));
            }
        }
        Ok(None)
    });
    forward(&socket, &asked)?;
    let heard = heard.join().map_err(|_| "the older instance failed")??;
    let expected = LaunchRequest {
        chat: None,
        paths: vec![link.project],
        ..asked
    };
    assert_eq!(heard, Some(expected));
    Ok(())
}
