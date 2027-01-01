//! What only Unix can do or show: raw sockets, sessions, killed guards.
#![cfg(unix)]

#[expect(dead_code, reason = "`connection.rs` uses the rest")]
mod support;

use std::io::{Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt as _;
use std::process::Command;
use std::time::Duration;

use nix::sys::signal::SigSet;
use serde_json::json;

use support::{
    ClientProcess, PROBE, SOON, TestResult, ask, field, is_running, kill, manager_of, scene,
    wait_until,
};

/// Sends `bytes` as they are and returns everything the manager answers until it hangs up.
fn raw(scene: &support::Scene, bytes: &[u8], hang_up: bool) -> TestResult<String> {
    let mut stream = UnixStream::connect(scene.place().join("manager.sock"))?;
    stream.set_read_timeout(Some(SOON))?;
    stream.write_all(bytes)?;
    if hang_up {
        stream.shutdown(std::net::Shutdown::Write)?;
    }
    let mut answer = Vec::new();
    // The manager may hang up before it read everything.
    if let Err(err) = stream.read_to_end(&mut answer)
        && err.kind() != std::io::ErrorKind::ConnectionReset
    {
        return Err(err.into());
    }
    Ok(String::from_utf8_lossy(&answer).into_owned())
}

fn framed(json: &str) -> TestResult<Vec<u8>> {
    let mut bytes = u32::try_from(json.len())?.to_be_bytes().to_vec();
    bytes.extend_from_slice(json.as_bytes());
    Ok(bytes)
}

#[test]
fn bad_messages_end_the_connection_and_nothing_else() -> TestResult {
    scene(|scene| {
        let mut client = scene.connect()?;
        let manager = manager_of(&mut client)?;
        let hello = framed(r#"{"type":"hello","protocol":1,"release":"1.0.0"}"#)?;
        let cut_off = framed(r#"{"type":"message","body":1}"#)?;
        let cut_off = cut_off.get(..12).ok_or("too short")?;
        for (what, bytes, hang_up, said) in [
            ("too long", vec![0xff; 4], false, "invalid_message"),
            ("not JSON", framed("nonsense")?, false, "invalid_message"),
            ("cut off", cut_off.to_vec(), true, ""),
            (
                "a piece from nowhere",
                framed(r#"{"type":"piece","message":1,"attachment":5,"data":""}"#)?,
                false,
                "invalid_message",
            ),
            (
                "not newer",
                framed(r#"{"type":"hand_over"}"#)?,
                false,
                "not_newer",
            ),
        ] {
            for greeted in [true, false] {
                let bytes = if greeted {
                    [hello.clone(), bytes.clone()].concat()
                } else {
                    bytes.clone()
                };
                let answer = raw(scene, &bytes, hang_up)?;
                assert!(answer.contains(r#""type":"hello""#), "{what}: {answer}");
                if greeted {
                    assert!(answer.contains(said), "{what}: {answer}");
                }
            }
        }
        let old = raw(
            scene,
            &framed(r#"{"type":"hello","protocol":0,"release":"0.9.0"}"#)?,
            false,
        )?;
        assert!(old.contains("update_needed"), "{old}");
        assert_eq!(manager_of(&mut client)?, manager);
        Ok(())
    })
}

/// The manager decides about the end itself: work may have begun since its last report.
#[test]
fn it_does_not_hand_over_while_something_works() -> TestResult {
    scene(|scene| {
        let mut client = scene.connect()?;
        let manager = manager_of(&mut client)?;
        ask(&mut client, json!({ "begin": "One" }))?;
        let newer = [
            framed(r#"{"type":"hello","protocol":7,"release":"9.0.0"}"#)?,
            framed(r#"{"type":"take_over"}"#)?,
        ];
        let answer = raw(scene, &newer.concat(), true)?;
        assert!(!answer.contains("bye"), "{answer}");
        assert_eq!(manager_of(&mut client)?, manager);
        ask(&mut client, json!({ "finish": "One" }))?;
        let answer = raw(scene, &newer.concat(), false)?;
        assert!(answer.contains("handed_over"), "{answer}");
        Ok(())
    })
}

#[test]
fn the_manager_goes_on_without_the_one_who_started_it() -> TestResult {
    scene(|scene| {
        let mut command = Command::new(PROBE);
        command.arg("client").process_group(0);
        let mut starter = ClientProcess::run(scene, &mut command)?;
        starter.line()?;
        let manager = starter.ask(&json!({ "begin": "One" }))?;
        assert_eq!(
            field(&manager, "session"),
            field(&manager, "pid"),
            "a session of its own"
        );
        // As a terminal does when its window is closed.
        let group = format!("-{}", starter.child.id());
        Command::new("kill").args(["-HUP", "--", &group]).status()?;
        starter.child.wait()?;
        std::thread::sleep(Duration::from_millis(200));

        let mut client = scene.connect()?;
        assert_eq!(field(&manager, "pid"), manager_of(&mut client)?);
        assert_eq!(scene.managers().len(), 1);
        ask(&mut client, json!({ "finish": "One" }))?;
        Ok(())
    })
}

/// The editor starts the manager from a background thread, which blocks nearly every signal on
/// macOS. Agents of such a manager never heard that their commands had ended.
#[test]
fn it_blocks_no_signals_when_the_one_who_started_it_does() -> TestResult {
    scene(|scene| {
        // Only this thread, which the test has for itself.
        SigSet::all().thread_block()?;
        let mut client = scene.connect()?;
        let manager = manager_of(&mut client)?;
        let started = ask(&mut client, json!({ "run": ["sleep", "600"] }))?;
        let program = field(&started, "started").as_u64().ok_or("not started")?;
        let program = u32::try_from(program)?;
        for pid in [program, manager] {
            Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .status()?;
            wait_until(|| !is_running(pid)).map_err(|_| format!("{pid} blocks the signal"))?;
        }
        assert!(scene.ends().concat().ends_with("Ok(Asked)"));
        Ok(())
    })
}

#[test]
fn a_stopped_client_holds_up_nobody() -> TestResult {
    scene(|scene| {
        let mut stopped = ClientProcess::start(scene)?;
        stopped.line()?;
        let pid = stopped.child.id().to_string();
        stopped.send(&json!({ "begin": "One" }))?;
        stopped.line()?;
        Command::new("kill").args(["-STOP", &pid]).status()?;
        let mut client = scene.connect()?;
        ask(&mut client, json!({ "finish": "One" }))?;
        // Not even a handover, which has to say goodbye to it.
        let mut handover = scene.program(1, "9.0.0").hand_over()?;
        let done = support::within(handover.next())?;
        assert!(
            matches!(done, Some(creso_manager::HandoverEvent::Done(Ok(_)))),
            "{done:?}"
        );
        assert!(scene.ends().concat().ends_with("Ok(HandedOver)"));
        Ok(())
    })
}

/// The shell that watches over the programs of the manager, which so far is only `program`.
fn guard_of(manager: u32, program: u32) -> TestResult<u32> {
    let children = Command::new("ps")
        .args(["-A", "-o", "ppid=,pid="])
        .output()?;
    let guard = String::from_utf8(children.stdout)?
        .lines()
        .filter_map(|line| line.trim().split_once(' '))
        .filter(|(parent, _)| *parent == manager.to_string())
        .filter_map(|(_, child)| child.trim().parse().ok())
        .find(|child| *child != program);
    Ok(guard.ok_or("no guard")?)
}

/// The manager and the shell that watches over its programs are killed together.
#[test]
fn the_next_manager_ends_what_is_left() -> TestResult {
    scene(|scene| {
        let mut client = scene.connect()?;
        let manager = manager_of(&mut client)?;
        let started = ask(&mut client, json!({ "run": ["sleep", "600"] }))?;
        let program = u32::try_from(field(&started, "started").as_u64().ok_or("not started")?)?;
        let guard = guard_of(manager, program)?;
        Command::new("kill")
            .args(["-STOP", &manager.to_string()])
            .status()?;
        kill(guard);
        kill(manager);
        wait_until(|| !is_running(manager) && !is_running(guard))?;
        assert!(is_running(program), "nobody was left to end it");
        let _client = scene.connect()?;
        wait_until(|| !is_running(program))
    })
}

/// A guard that somebody ended is replaced, and the new one knows what runs already.
#[test]
fn a_lost_guard_is_replaced() -> TestResult {
    scene(|scene| {
        let mut client = scene.connect()?;
        let manager = manager_of(&mut client)?;
        let mut programs = Vec::new();
        for _ in 0..2 {
            let started = ask(&mut client, json!({ "run": ["sleep", "600"] }))?;
            programs.push(u32::try_from(
                field(&started, "started").as_u64().ok_or("not started")?,
            )?);
            if programs.len() == 1 {
                let guard = guard_of(manager, *programs.first().ok_or("none")?)?;
                kill(guard);
                wait_until(|| !is_running(guard))?;
            }
        }
        kill(manager);
        wait_until(|| !programs.iter().any(|&pid| is_running(pid)))
    })
}
