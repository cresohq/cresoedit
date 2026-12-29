//! Clients and managers in real processes, on every system.

mod support;

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use creso_manager::{ClientEvent, Closed, ConnectError, HandoverEvent, SendError};
use serde_json::{Value, json};

use support::{
    ClientProcess, SOON, TestResult, ask, event, field, is_running, kill, manager_of, message,
    scene, wait_until, within,
};

#[test]
fn twenty_clients_at_once_get_one_manager() -> TestResult {
    scene(|scene| {
        let mut clients = (0..20)
            .map(|_| ClientProcess::start(scene))
            .collect::<TestResult<Vec<_>>>()?;
        let mut managers = Vec::new();
        for client in &mut clients {
            assert!(client.line()?.starts_with("connected"));
            managers.push(field(&client.ask(&json!({}))?, "pid").to_string());
        }
        assert_eq!(scene.managers().len(), 1);
        managers.dedup();
        assert_eq!(managers, scene.managers());
        for client in clients {
            client.close()?;
        }
        wait_until(|| scene.ends().len() == 1)?;
        assert!(scene.ends().concat().ends_with("Ok(NothingToDo)"));
        Ok(())
    })
}

/// Connects again and again while managers end, from several threads.
#[test]
fn it_never_ends_on_a_client_that_is_connecting() -> TestResult {
    scene(|scene| {
        thread::scope(|threads| {
            let clients: Vec<_> = (0..4)
                .map(|_| {
                    threads.spawn(|| -> TestResult {
                        for number in 0..25 {
                            let mut client = scene.connect()?;
                            let answer = ask(&mut client, json!({ "echo": number }))?;
                            assert_eq!(field(&answer, "echo"), number);
                            client.close();
                        }
                        Ok(())
                    })
                })
                .collect();
            for client in clients {
                client.join().map_err(|_| "a client panicked")??;
            }
            Ok(())
        })
    })
}

#[test]
fn a_crashed_manager_does_not_get_in_the_way() -> TestResult {
    scene(|scene| {
        for _ in 0..3 {
            let mut client = scene.connect()?;
            kill(manager_of(&mut client)?);
            let closed = event(&mut client)?;
            assert!(
                matches!(
                    closed,
                    ClientEvent::Closed(Closed::Gone | Closed::Broken(_))
                ),
                "{closed:?}"
            );
            assert!(within(client.next())?.is_none(), "nothing follows");
            assert!(matches!(
                client.sender().send(json!(1)),
                Err(SendError::Closed)
            ));
        }
        assert_eq!(scene.managers().len(), 3);
        Ok(())
    })
}

#[test]
fn a_newer_program_takes_over_once_nothing_works() -> TestResult {
    scene(|scene| {
        let mut old = scene.connect()?;
        let old_manager = manager_of(&mut old)?;
        for title in ["One", "Two"] {
            ask(&mut old, json!({ "begin": title }))?;
        }

        // The version of the protocol fits, so the newer one can work with it until then.
        let newer = scene.program(1, "1.1.0");
        let mut meanwhile = newer.connect()?;
        assert_eq!(manager_of(&mut meanwhile)?, old_manager);

        let mut handover = newer.hand_over()?;
        for expected in [["One", "Two"].as_slice(), &["Two"]] {
            let Some(HandoverEvent::Waiting(report)) = within(handover.next())? else {
                return Err("it does not say what it waits for".into());
            };
            let titles: Vec<_> = report.work.iter().map(|work| work.title.as_str()).collect();
            assert_eq!(titles, expected);
            assert_eq!(manager_of(&mut meanwhile)?, old_manager);
            let done = expected.first().copied();
            ask(&mut old, json!({ "finish": done }))?;
        }
        let Some(HandoverEvent::Done(result)) = within(handover.next())? else {
            return Err("it still waits".into());
        };
        let mut client = result?;
        assert_eq!(client.manager().release, "1.1.0");
        assert_ne!(manager_of(&mut client)?, old_manager);
        for mut client in [old, meanwhile] {
            let closed = event(&mut client)?;
            assert!(
                matches!(closed, ClientEvent::Closed(Closed::HandedOver)),
                "{closed:?}"
            );
        }
        assert!(scene.ends().concat().ends_with("Ok(HandedOver)"));
        assert_eq!(scene.managers().len(), 2);
        Ok(())
    })
}

#[test]
fn both_sides_learn_who_needs_the_update() -> TestResult {
    scene(|scene| {
        let old = scene.program(1, "1.0.0");
        let new = scene.program(2, "2.0.0");
        let old_client = old.connect()?;
        let result = new.connect();
        assert!(
            matches!(&result, Err(ConnectError::ManagerOutdated(manager)) if manager.release == "1.0.0"),
            "{result:?}"
        );

        // Old programs that try to come back meanwhile find the new manager and start none.
        let tries =
            thread::spawn(move || (0..20).map(|_| old.connect().map(drop)).collect::<Vec<_>>());
        let mut handover = new.hand_over()?;
        let done = within(handover.next())?;
        let Some(HandoverEvent::Done(Ok(client))) = done else {
            return Err(format!("no handover: {done:?}").into());
        };
        assert_eq!(client.manager().protocol, 2);
        drop(old_client);
        for result in tries.join().map_err(|_| "panicked")? {
            assert!(
                matches!(&result, Ok(()) | Err(ConnectError::UpdateThisProgram(_))),
                "{result:?}"
            );
        }
        let late = scene.program(1, "1.0.0").connect();
        assert!(
            matches!(&late, Err(ConnectError::UpdateThisProgram(manager)) if manager.release == "2.0.0"),
            "{late:?}"
        );
        assert_eq!(scene.managers().len(), 2);

        let mut refused = scene.program(1, "1.0.0").hand_over()?;
        assert!(matches!(
            within(refused.next())?,
            Some(HandoverEvent::Done(Err(ConnectError::NotNewer(_))))
        ));
        Ok(())
    })
}

#[test]
fn a_dropped_handover_leaves_the_manager_alone() -> TestResult {
    scene(|scene| {
        let mut old = scene.connect()?;
        let manager = manager_of(&mut old)?;
        ask(&mut old, json!({ "begin": "One" }))?;
        let mut handover = scene.program(1, "1.1.0").hand_over()?;
        assert!(matches!(
            within(handover.next())?,
            Some(HandoverEvent::Waiting(_))
        ));
        drop(handover);
        ask(&mut old, json!({ "finish": "One" }))?;
        assert_eq!(manager_of(&mut old)?, manager);
        Ok(())
    })
}

#[test]
fn a_client_that_does_not_read_holds_up_nobody() -> TestResult {
    scene(|scene| {
        let mut stuck = scene.connect()?;
        // Far more than the manager keeps, and nobody fetches it.
        stuck.sender().send(json!({ "flood": 100_000 }))?;
        let mut other = scene.connect()?;
        for number in 0..50 {
            let begun = Instant::now();
            ask(&mut other, json!({ "echo": number }))?;
            assert!(begun.elapsed() < Duration::from_secs(5));
        }
        let accepted = scene.folder().join("accepted");
        wait_until(|| !support::lines(&accepted).is_empty())?;
        let kept: usize = support::lines(&accepted).concat().parse()?;
        assert!(kept * 64 * 1024 <= 8 * 1024 * 1024, "{kept} messages");

        // It only was slow: everything it was promised arrives, and then it hears of the room.
        for _ in 0..kept {
            assert!(message(&mut stuck)?.body.is_string());
        }
        assert_eq!(message(&mut stuck)?.body, "room");
        Ok(())
    })
}

#[test]
fn large_attachments_arrive_whole() -> TestResult {
    scene(|scene| {
        let mut client = scene.connect()?;
        let large: Arc<[u8]> = (0..20_000_000_u32).map(|n| n.to_le_bytes()[0]).collect();
        let attachments = vec![Arc::clone(&large), Arc::from([].as_slice())];
        client
            .sender()
            .send_with(json!({ "echo": "large" }), attachments)?;
        client.sender().send(json!({ "echo": "small" }))?;
        assert_eq!(
            field(&message(&mut client)?.body, "echo"),
            "small",
            "it overtakes"
        );
        let answer = message(&mut client)?;
        assert_eq!(field(&answer.body, "echo"), "large");
        let sizes: Vec<_> = answer.attachments.iter().map(Vec::len).collect();
        assert_eq!(sizes, [large.len(), 0]);
        assert!(
            answer
                .attachments
                .first()
                .is_some_and(|got| **got == *large)
        );
        Ok(())
    })
}

#[test]
fn a_failing_service_loses_one_client() -> TestResult {
    scene(|scene| {
        let mut client = scene.connect()?;
        let mut other = scene.connect()?;
        let manager = manager_of(&mut other)?;
        client.sender().send(json!({ "panic": true }))?;
        let closed = event(&mut client)?;
        assert!(matches!(closed, ClientEvent::Closed(_)), "{closed:?}");
        assert_eq!(manager_of(&mut other)?, manager);
        Ok(())
    })
}

/// A program that runs until it is ended, and one more it starts itself.
fn long_program() -> Value {
    if cfg!(windows) {
        json!(["cmd", "/c", "%SystemRoot%\\System32\\ping -n 600 127.0.0.1"])
    } else {
        json!(["sh", "-c", "sleep 600 & wait"])
    }
}

#[test]
fn programs_end_with_the_manager() -> TestResult {
    scene(|scene| {
        for killed in [true, false] {
            let mut client = scene.connect()?;
            let manager = manager_of(&mut client)?;
            let mut programs = Vec::new();
            for how in ["run", "run", "tie"] {
                let started = ask(&mut client, json!({ how: long_program() }))?;
                let pid = field(&started, "started").as_u64().ok_or("not started")?;
                programs.push(u32::try_from(pid)?);
            }
            wait_until(|| members(&programs).len() == 2 * programs.len())?;
            let all = members(&programs);
            if killed {
                kill(manager);
            } else {
                client.close();
            }
            wait_until(|| !is_running(manager))?;
            wait_until(|| !all.iter().any(|&pid| is_running(pid)))?;
        }
        Ok(())
    })
}

/// The programs and the ones they started.
#[cfg(unix)]
fn members(leaders: &[u32]) -> Vec<u32> {
    let output = std::process::Command::new("ps")
        .args(["-A", "-o", "pgid=,pid="])
        .output()
        .map_or_default(|output| String::from_utf8_lossy(&output.stdout).into_owned());
    output
        .lines()
        .filter_map(|line| {
            let mut numbers = line.split_whitespace().map(str::parse::<u32>);
            let group = numbers.next()?.ok()?;
            let member = numbers.next()?.ok()?;
            leaders.contains(&group).then_some(member)
        })
        .collect()
}

/// One question for all of them, because PowerShell takes its time to start.
#[cfg(windows)]
fn members(leaders: &[u32]) -> Vec<u32> {
    let query = "Get-CimInstance Win32_Process -Filter 'Name=\"PING.EXE\"' | \
        ForEach-Object { \"$($_.ParentProcessId) $($_.ProcessId)\" }";
    let output = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", query])
        .output()
        .map_or_default(|output| String::from_utf8_lossy(&output.stdout).into_owned());
    let started = output.lines().filter_map(|line| {
        let (parent, pid) = line.trim().split_once(' ')?;
        let is_ours = leaders.contains(&parent.parse().ok()?);
        is_ours.then(|| pid.parse().ok())?
    });
    leaders.iter().copied().chain(started).collect()
}

#[test]
fn it_can_be_told_to_end_with_its_clients() -> TestResult {
    scene(|scene| {
        let connector = scene.connector(1, "1.0.0", |launch| {
            launch.env("PROBE_ENDS_WITH_CLIENTS", "1")
        });
        let mut client = connector.connect()?;
        let manager = manager_of(&mut client)?;
        ask(&mut client, json!({ "begin": "One" }))?;
        drop(client);
        wait_until(|| !is_running(manager))
    })
}

/// Prints how long things take: `cargo test -p creso-manager --release measure -- --nocapture`.
#[test]
fn measure() -> TestResult {
    scene(|scene| {
        let begun = Instant::now();
        let mut client = scene.connect()?;
        let start = begun.elapsed();
        let mut trips = Vec::new();
        for number in 0..2000 {
            let begun = Instant::now();
            ask(&mut client, json!({ "echo": number }))?;
            trips.push(begun.elapsed());
        }
        trips.sort_unstable();
        let at = |share: usize| trips.get(trips.len() * share / 100).copied();
        let report = format!(
            "start {start:?}, round trip: median {:?}, 99 % below {:?}\n",
            at(50).unwrap_or_default(),
            at(99).unwrap_or_default()
        );
        std::io::Write::write_all(&mut std::io::stdout(), report.as_bytes())?;
        assert!(start < SOON && at(50) < Some(Duration::from_millis(50)));
        Ok(())
    })
}
