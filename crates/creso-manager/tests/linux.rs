//! What only Linux can show: other users, idle processes, and `AppImage`s.
#![cfg(target_os = "linux")]

#[expect(dead_code, reason = "`connection.rs` uses the rest")]
mod support;

use std::fs::{self, Permissions};
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::process::Command;
use std::time::Duration;

use serde_json::json;

use support::{
    ClientProcess, PROBE, TestResult, ask, field, is_running, manager_of, scene, wait_until,
};

/// Another user is refused twice: by the folder, and by the manager if the folder were open.
/// Needs a second user, which Linux lends without rights when `/etc/subuid` allows it.
#[test]
fn another_user_is_refused() -> TestResult {
    let as_other = |program: &str| {
        let mut command = Command::new("unshare");
        command
            .args(["--user", "--map-auto", "--map-root-user", "setpriv"])
            .args([
                "--reuid",
                "1234",
                "--regid",
                "1234",
                "--clear-groups",
                program,
            ]);
        command
    };
    if !as_other("true")
        .status()
        .is_ok_and(|status| status.success())
    {
        let skipped = b"skipped: this system lends no second user\n";
        return Ok(std::io::stdout().write_all(skipped)?);
    }
    scene(move |scene| {
        let mut client = scene.connect()?;
        let manager = manager_of(&mut client)?;
        let socket = scene.place().join("manager.sock");
        let try_it = || -> TestResult<String> {
            let script = "import socket,sys\n\
                s=socket.socket(socket.AF_UNIX)\n\
                s.settimeout(10)\n\
                try:\n  s.connect(sys.argv[1]); print('heard', len(s.recv(100)))\n\
                except OSError as e: print(type(e).__name__)";
            let output = as_other("python3")
                .args(["-c", script])
                .arg(&socket)
                .output()?;
            Ok(String::from_utf8(output.stdout)?.trim().to_owned())
        };
        let open = |mode| {
            fs::set_permissions(scene.folder(), Permissions::from_mode(0o755))?;
            fs::set_permissions(scene.place(), Permissions::from_mode(mode))?;
            fs::set_permissions(&socket, Permissions::from_mode(0o666))
        };
        open(0o700)?;
        assert_eq!(try_it()?, "PermissionError");
        open(0o755)?;
        assert_eq!(try_it()?, "heard 0", "it hangs up without a word");
        assert_eq!(manager_of(&mut client)?, manager);
        Ok(())
    })
}

/// Counts how often the system had to run any thread of the processes.
fn wake_ups(pids: &[u32]) -> TestResult<u64> {
    let mut sum = 0;
    for pid in pids {
        for thread in fs::read_dir(format!("/proc/{pid}/task"))? {
            let status = fs::read_to_string(thread?.path().join("status"))?;
            for line in status.lines().filter(|line| line.contains("ctxt_switches")) {
                sum += line
                    .rsplit('\t')
                    .next()
                    .ok_or("no number")?
                    .parse::<u64>()?;
            }
        }
    }
    Ok(sum)
}

#[test]
fn nothing_runs_while_three_clients_are_idle() -> TestResult {
    scene(|scene| {
        let mut clients = Vec::new();
        for _ in 0..3 {
            let mut client = ClientProcess::start(scene)?;
            client.line()?;
            client.ask(&json!({ "run": ["sleep", "600"] }))?;
            clients.push(client);
        }
        let mut pids: Vec<u32> = clients.iter().map(|client| client.child.id()).collect();
        pids.push(scene.managers().concat().parse()?);
        // On a busy computer the start takes a moment to settle. A timer never does.
        let mut quiet = false;
        for _ in 0..5 {
            let before = wake_ups(&pids)?;
            std::thread::sleep(Duration::from_secs(3));
            quiet = wake_ups(&pids)? == before;
            if quiet {
                break;
            }
        }
        assert!(quiet, "something wakes up again and again");
        for client in clients {
            client.close()?;
        }
        Ok(())
    })
}

/// A client from an `AppImage` starts the image itself, not the program in the mounted one.
#[test]
fn an_app_image_is_started_through_its_file() -> TestResult {
    scene(|scene| {
        let image = scene.folder().join("Creso Edit.AppImage");
        let log = scene.folder().join("image");
        let script = format!(
            "#!/bin/sh\necho \"$* $APPDIR\" >> '{}'\nexec '{PROBE}' \"$@\"\n",
            log.display()
        );
        fs::write(&image, script)?;
        fs::set_permissions(&image, Permissions::from_mode(0o700))?;
        let mounted = std::path::Path::new(PROBE).parent().ok_or("no folder")?;
        for (appdir, through_image) in [(mounted, true), (scene.folder(), false)] {
            let _ = fs::remove_file(&log);
            let connector = scene.connector(1, "1.0.0", |launch| {
                launch.env("APPIMAGE", &image).env("APPDIR", appdir)
            });
            let mut client = connector.connect()?;
            let manager = manager_of(&mut client)?;
            let answer = ask(&mut client, json!({}))?;
            assert_eq!(field(&answer, "session"), field(&answer, "pid"));
            let expected: &[&str] = if through_image {
                &["--chat-manager "]
            } else {
                &[]
            };
            assert_eq!(support::lines(&log), expected);
            client.close();
            wait_until(|| !is_running(manager))?;
        }
        Ok(())
    })
}
