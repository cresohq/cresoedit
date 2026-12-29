//! The manager continues as another program: real files that are replaced while it runs.
#![cfg(unix)]

#[expect(dead_code, reason = "`connection.rs` uses the rest")]
mod support;

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use creso_manager::{
    Client, ClientEvent, Closed, Connector, Greeting, HandoverEvent, Launch, Place,
};
use serde_json::json;

use support::{
    PROBE, Scene, TestResult, ask, event, field, lines, manager_of, scene, wait_until, within,
};

/// Puts `program` in the place of the one at `path`, as an update does.
fn replace(path: &Path, program: &str) -> TestResult {
    let next = path.with_extension("next");
    fs::write(&next, program)?;
    fs::set_permissions(&next, Permissions::from_mode(0o755))?;
    Ok(fs::rename(next, path)?)
}

/// The next version of the program: says something of its own first, as an `AppImage` may.
fn next_version(protocol: u32) -> String {
    format!(
        "#!/bin/sh\necho mounting\nPROBE_PROTOCOL={protocol} PROBE_RELEASE=1.1.0 exec '{PROBE}' \"$@\"\n"
    )
}

/// A program of the given version in the folder of the test, and how to connect with it.
fn installed(scene: &Scene, name: &str, release: &str) -> TestResult<(PathBuf, Connector)> {
    let path = scene.folder().join(name);
    if !path.exists() {
        // Written by another process: one that starts meanwhile would keep it open.
        assert!(Command::new("cp").arg(PROBE).arg(&path).status()?.success());
    }
    let greeting = Greeting {
        protocol: 1,
        release: release.to_owned(),
        can: Vec::new(),
        program: Some(path.clone()),
    };
    let launch = Launch::program(&path)
        .env("PROBE_DIR", scene.folder())
        .env("PROBE_PROTOCOL", "1")
        .env("PROBE_RELEASE", release);
    let connector = Connector::new(Place::in_folder(&scene.place()), greeting, launch);
    Ok((path, connector))
}

fn is_handed_over(client: &mut Client) -> TestResult {
    let closed = event(client)?;
    assert!(
        matches!(closed, ClientEvent::Closed(Closed::HandedOver)),
        "{closed:?}"
    );
    Ok(())
}

fn waits(client: &mut Client) -> TestResult<bool> {
    Ok(field(&ask(client, json!({}))?, "waits") == true)
}

/// The new version was looked at and does not take over. Its first start may take a while.
fn is_left_alone(client: &mut Client) -> TestResult {
    std::thread::sleep(Duration::from_secs(2));
    for _ in 0..200 {
        if !waits(client)? {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("it is tried again".into())
}

#[test]
fn work_holds_up_a_new_version_and_nothing_else_does() -> TestResult {
    scene(|scene| {
        let (path, connector) = installed(scene, "program", "1.0.0")?;
        let mut client = connector.connect()?;
        let old = manager_of(&mut client)?;
        ask(&mut client, json!({ "begin": "One" }))?;
        ask(&mut client, json!({ "stay": true }))?;
        ask(&mut client, json!({ "remember": "a secret" }))?;
        assert!(!waits(&mut client)?);

        replace(&path, &next_version(1))?;
        while !waits(&mut client)? {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(manager_of(&mut client)?, old);
        ask(&mut client, json!({ "finish": "One" }))?;
        is_handed_over(&mut client)?;

        // Whoever comes in that moment starts no manager of its own.
        let mut client = connector.connect()?;
        assert_ne!(manager_of(&mut client)?, old);
        assert_eq!(client.manager().release, "1.1.0");
        assert_eq!(scene.managers().len(), 2);
        assert_eq!(lines(&scene.folder().join("inherited")), ["a secret"]);
        assert!(!waits(&mut client)?);
        Ok(())
    })
}

#[test]
fn work_that_just_began_holds_up_a_new_version_too() -> TestResult {
    scene(|scene| {
        let (path, connector) = installed(scene, "program", "1.0.0")?;
        let mut client = connector.connect()?;
        let old = manager_of(&mut client)?;
        ask(&mut client, json!({ "begin late": "One" }))?;
        replace(&path, &next_version(1))?;
        wait_until(|| scene.folder().join("late").exists())?;
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(manager_of(&mut client)?, old);
        assert!(waits(&mut client)?);
        ask(&mut client, json!({ "finish": "One" }))?;
        is_handed_over(&mut client)?;
        assert_ne!(manager_of(&mut connector.connect()?)?, old);
        assert_eq!(lines(&scene.folder().join("follows")), ["true"]);
        Ok(())
    })
}

#[test]
fn it_changes_without_a_client() -> TestResult {
    scene(|scene| {
        let (path, connector) = installed(scene, "program", "1.0.0")?;
        let mut client = connector.connect()?;
        ask(&mut client, json!({ "stay": true }))?;
        client.close();
        replace(&path, &next_version(1))?;
        // The new one has no reason to stay here.
        wait_until(|| scene.ends().len() == 2)?;
        assert_eq!(scene.managers().len(), 2);
        assert!(scene.ends().concat().contains("Ok(HandedOver)"));
        Ok(())
    })
}

/// A new version that is only `program` changes nothing. `served`: how often the old manager
/// begins.
fn goes_on(program: String, served: usize) -> TestResult {
    scene(move |scene| {
        let (path, connector) = installed(scene, "program", "1.0.0")?;
        let mut client = connector.connect()?;
        let old = manager_of(&mut client)?;
        ask(&mut client, json!({ "stay": true }))?;
        ask(&mut client, json!({ "remember": "a secret" }))?;
        replace(&path, &program)?;
        if served == 2 {
            is_handed_over(&mut client)?;
            client = connector.connect()?;
            assert_eq!(lines(&scene.folder().join("inherited")), ["a secret"]);
            assert!(!waits(&mut client)?, "it is not tried again");
        } else {
            is_left_alone(&mut client)?;
        }
        assert_eq!(manager_of(&mut client)?, old);
        assert_eq!(scene.managers().len(), served);

        // The next update is another try.
        replace(&path, &next_version(1))?;
        is_handed_over(&mut client)?;
        assert_ne!(manager_of(&mut connector.connect()?)?, old);
        Ok(())
    })
}

#[test]
fn it_goes_on_when_the_new_version_is_no_program() -> TestResult {
    goes_on(String::from("nonsense"), 1)
}

#[test]
fn it_goes_on_when_the_new_version_ends_at_once() -> TestResult {
    goes_on(String::from("#!/bin/sh\nexit 1\n"), 1)
}

#[test]
fn it_goes_on_when_the_new_version_does_not_listen() -> TestResult {
    let hello = r#"creso-manager {"hello":{"protocol":1,"release":"1.1.0"}}"#;
    goes_on(
        format!("#!/bin/sh\necho '{hello}'\nread length\nexit 1\n"),
        2,
    )
}

#[test]
fn it_becomes_the_newer_program_that_connects() -> TestResult {
    scene(|scene| {
        let (_, connector) = installed(scene, "program", "1.0.0")?;
        let mut client = connector.connect()?;
        let old = manager_of(&mut client)?;
        // Another program of the same version changes nothing.
        let (_, same) = installed(scene, "other", "1.0.0")?;
        assert_eq!(manager_of(&mut same.connect()?)?, old);

        let newer = scene.folder().join("newer");
        replace(&newer, &next_version(1))?;
        let (_, newer) = installed(scene, "newer", "1.1.0")?;
        let _newer = newer.connect()?;
        is_handed_over(&mut client)?;
        assert_eq!(connector.connect()?.manager().release, "1.1.0");
        Ok(())
    })
}

/// A program that is still running after its update would lose its chats otherwise.
#[test]
fn other_messages_wait_until_nobody_is_connected() -> TestResult {
    scene(|scene| {
        let (path, connector) = installed(scene, "program", "1.0.0")?;
        let mut client = connector.connect()?;
        let old = manager_of(&mut client)?;
        ask(&mut client, json!({ "stay": true }))?;
        replace(&path, &next_version(2))?;
        is_left_alone(&mut client)?;
        assert_eq!(manager_of(&mut client)?, old);
        client.close();
        wait_until(|| scene.managers().len() == 2)
    })
}

#[test]
fn a_program_that_does_not_want_to_wait_stops_the_work() -> TestResult {
    scene(|scene| {
        let mut client = scene.connect()?;
        ask(&mut client, json!({ "begin": "One" }))?;
        let mut handover = scene.program(2, "2.0.0").hand_over()?;
        assert!(matches!(
            within(handover.next())?,
            Some(HandoverEvent::Waiting(_))
        ));
        handover.now();
        let done = within(handover.next())?;
        assert!(matches!(done, Some(HandoverEvent::Done(Ok(_)))), "{done:?}");
        Ok(())
    })
}

#[test]
fn it_ends_properly_when_the_system_asks() -> TestResult {
    scene(|scene| {
        let mut client = scene.connect()?;
        let manager = manager_of(&mut client)?.to_string();
        ask(&mut client, json!({ "begin": "One" }))?;
        Command::new("kill").args(["-TERM", &manager]).status()?;
        wait_until(|| scene.ends().concat().ends_with("Ok(Asked)"))
    })
}
