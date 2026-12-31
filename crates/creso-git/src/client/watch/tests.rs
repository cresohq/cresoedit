use std::time::Duration;

use super::{GitCancelToken, Stop, Watch, describe_duration, strip_progress};
use crate::GitErrorCode;

#[test]
fn stop_reason_prefers_cancel_then_total_then_stall() {
    let token = GitCancelToken::new();
    let watch = Watch {
        cancel: Some(&token),
        stall_timeout: Some(Duration::from_secs(120)),
        total_timeout: Some(Duration::from_secs(600)),
        silent_steps: false,
    };
    let secs = Duration::from_secs;
    assert_eq!(watch.stop_reason(secs(30), secs(5)), None);
    assert_eq!(
        watch.stop_reason(secs(130), secs(120)),
        Some(Stop::Stalled(secs(120)))
    );
    assert_eq!(
        watch.stop_reason(secs(600), secs(0)),
        Some(Stop::TimedOut(secs(600)))
    );
    // Steady output keeps a long transfer alive below the overall limit.
    assert_eq!(watch.stop_reason(secs(590), secs(1)), None);
    token.cancel();
    assert_eq!(watch.stop_reason(secs(1), secs(0)), Some(Stop::Cancelled));
}

#[test]
fn local_watch_never_stops_without_limits() {
    let watch = Watch::default();
    assert_eq!(
        watch.stop_reason(Duration::from_hours(24), Duration::from_hours(24)),
        None
    );
}

#[test]
fn cancel_token_clones_share_the_flag() {
    let token = GitCancelToken::new();
    let clone = token.clone();
    assert!(!token.is_cancelled());
    clone.cancel();
    assert!(token.is_cancelled());
}

#[test]
fn stop_errors_carry_codes_and_messages() {
    let network = Watch::default();
    let silent = Watch {
        silent_steps: true,
        ..Watch::default()
    };
    let cancelled = Stop::Cancelled.into_error(&["push", "--progress"], &network);
    assert!(cancelled.is_cancelled());
    let stalled = Stop::Stalled(Duration::from_secs(120)).into_error(&["pull"], &network);
    assert_eq!(stalled.code(), GitErrorCode::NetworkTimeout);
    assert!(stalled.to_string().contains("No progress for 2 minutes"));
    assert!(!stalled.to_string().contains("hooks"), "{stalled}");
    let hooks = Stop::Stalled(Duration::from_mins(10)).into_error(&["push"], &silent);
    assert_eq!(hooks.code(), GitErrorCode::NetworkTimeout);
    assert!(
        hooks.to_string().contains("No progress for 10 minutes")
            && hooks.to_string().contains("Git hooks"),
        "{hooks}"
    );
    let background = Stop::TimedOut(Duration::from_secs(15)).into_error(&["fetch"], &network);
    assert!(background.to_string().contains("timed out after 15s"));
}

#[test]
fn strips_progress_but_keeps_messages() {
    let stderr = "remote: Enumerating objects: 5, done.\n\
        remote: Counting objects:  20% (1/5)\rremote: Counting objects: 100% (5/5), done.\n\
        Receiving objects:  40% (2/5)\rReceiving objects: 100% (5/5), done.\n\
        CONFLICT (content): Merge conflict in a.txt\n\
        remote: TF402455: Pushes to this branch are not permitted\r\n\
        remote: Error: 403 access denied\n\
        error: failed to push some refs to 'origin'\n\
        hint: Updates were rejected\n";
    assert_eq!(
        strip_progress(stderr),
        "CONFLICT (content): Merge conflict in a.txt\n\
         remote: TF402455: Pushes to this branch are not permitted\n\
         remote: Error: 403 access denied\n\
         error: failed to push some refs to 'origin'\n\
         hint: Updates were rejected"
    );
    assert_eq!(
        strip_progress("fatal: unable to access 'x'"),
        "fatal: unable to access 'x'"
    );
}

#[test]
fn describes_durations_in_words() {
    assert_eq!(describe_duration(Duration::from_secs(120)), "2 minutes");
    assert_eq!(describe_duration(Duration::from_secs(60)), "1 minute");
    assert_eq!(describe_duration(Duration::from_secs(45)), "45 seconds");
    assert_eq!(describe_duration(Duration::from_secs(1)), "1 second");
    assert_eq!(describe_duration(Duration::from_millis(300)), "300 ms");
}

#[cfg(unix)]
mod processes {
    use std::error::Error;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    use tempfile::{TempDir, tempdir};

    use super::super::GitCancelToken;
    use crate::{GitErrorCode, GitRepo};

    /// A repository whose `origin` uses a fake `ssh` that runs `script`.
    struct FakeRemote {
        temp: TempDir,
        repo: GitRepo,
    }

    impl FakeRemote {
        fn new(script_body: &str) -> Result<Self, Box<dyn Error>> {
            let temp = tempdir()?;
            let root = temp.path().join("repo");
            fs::create_dir(&root)?;
            let script = temp.path().join("fake-ssh.sh");
            let pid_file = temp.path().join("ssh.pid");
            let pid = pid_file.display();
            // Written atomically so readers never see an empty file.
            let header = format!("echo $$ > \"{pid}.tmp\" && mv \"{pid}.tmp\" \"{pid}\"");
            fs::write(&script, format!("{header}\n{script_body}\n"))?;
            // Run through `/bin/sh` instead of executing the file: macOS scans
            // every new executable on its first exec, one at a time, which can
            // take longer than the tests' timeouts when they run in parallel.
            let script_arg = format!("/bin/sh '{}'", script.display());
            for args in [
                vec!["init", "-b", "main"],
                vec!["remote", "add", "origin", "ssh://fake.invalid/repo.git"],
                vec!["config", "core.sshCommand", script_arg.as_str()],
                vec!["config", "ssh.variant", "simple"],
            ] {
                let status = Command::new("git")
                    .arg("-C")
                    .arg(&root)
                    .args(&args)
                    .status()?;
                if !status.success() {
                    return Err(format!("git {args:?} failed").into());
                }
            }
            let repo = GitRepo::discover(&root)?;
            Ok(Self { temp, repo })
        }

        fn pid_file(&self) -> PathBuf {
            self.temp.path().join("ssh.pid")
        }
    }

    fn wait_for_pid(pid_file: &Path) -> Result<String, Box<dyn Error>> {
        let deadline = Instant::now() + Duration::from_secs(60);
        while Instant::now() < deadline {
            if let Ok(pid) = fs::read_to_string(pid_file) {
                return Ok(pid.trim().to_owned());
            }
            thread::sleep(Duration::from_millis(20));
        }
        Err("fake ssh never started".into())
    }

    fn process_alive(pid: &str) -> Result<bool, Box<dyn Error>> {
        Ok(Command::new("kill")
            .args(["-0", pid])
            .stderr(Stdio::null())
            .status()?
            .success())
    }

    fn assert_process_gone(pid: &str) -> Result<(), Box<dyn Error>> {
        let deadline = Instant::now() + Duration::from_secs(60);
        while Instant::now() < deadline {
            if !process_alive(pid)? {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(50));
        }
        Err(format!("fake ssh {pid} still runs after the git process was stopped").into())
    }

    #[test]
    fn hooks_and_lfs_switch_to_the_longer_stall_limit() -> Result<(), Box<dyn Error>> {
        let remote = FakeRemote::new("exit 1")?;
        let repo = &remote.repo;
        let secs = Duration::from_secs;
        let observable = |watch: super::super::Watch<'_>| {
            watch.stall_timeout == Some(super::super::NETWORK_STALL_TIMEOUT)
                && watch.total_timeout.is_none()
        };
        let silent = |watch: super::super::Watch<'_>| {
            watch.stall_timeout == Some(super::super::NETWORK_TOTAL_TIMEOUT)
                && watch.total_timeout.is_none()
        };
        // A fresh repository only has `*.sample` hooks: every transfer reports progress.
        for subcommand in ["fetch", "pull", "push"] {
            assert!(observable(repo.network_watch(subcommand)), "{subcommand}");
        }

        let git_dir = remote.temp.path().join("repo").join(".git");
        fs::write(
            git_dir.join("hooks").join("pre-push"),
            "#!/bin/sh
sleep 300
",
        )?;
        let push = repo.network_watch("push");
        assert!(silent(push));
        assert!(observable(repo.network_watch("pull")));
        // Regression (#196): a push that keeps printing progress runs past 10 minutes...
        assert_eq!(push.stop_reason(secs(3600), secs(1)), None);
        // ...while a hook that prints nothing still gets 10 minutes, not the 2-minute stall limit.
        assert_eq!(push.stop_reason(secs(300), secs(300)), None);
        assert_eq!(
            push.stop_reason(secs(900), secs(600)),
            Some(super::super::Stop::Stalled(secs(600)))
        );

        fs::create_dir_all(git_dir.join("lfs"))?;
        let pull = repo.network_watch("pull");
        assert!(silent(pull));
        assert_eq!(pull.stop_reason(secs(3600), secs(1)), None);
        assert!(observable(repo.network_watch("fetch")));
        Ok(())
    }

    #[test]
    fn cancel_stops_a_fetch_that_never_finishes() -> Result<(), Box<dyn Error>> {
        let remote = FakeRemote::new("exec sleep 300")?;
        let token = GitCancelToken::new();
        let repo = remote.repo.clone().with_cancel_token(token.clone());
        let pid_file = remote.pid_file();
        let canceller = thread::spawn(move || {
            let pid = wait_for_pid(&pid_file).map_err(|err| err.to_string());
            token.cancel();
            pid
        });

        let started = Instant::now();
        let result = repo.fetch();
        let pid = canceller.join().map_err(|_| "canceller panicked")??;

        let err = result.err().ok_or("fetch should have been cancelled")?;
        assert!(err.is_cancelled(), "unexpected error: {err}");
        assert!(started.elapsed() < Duration::from_secs(30));
        assert_process_gone(&pid)
    }

    #[test]
    fn a_cancelled_token_does_not_start_git() -> Result<(), Box<dyn Error>> {
        let remote = FakeRemote::new("exec sleep 300")?;
        let token = GitCancelToken::new();
        token.cancel();
        let err = remote
            .repo
            .clone()
            .with_cancel_token(token)
            .push()
            .err()
            .ok_or("push should not run")?;
        assert!(err.is_cancelled());
        assert!(!remote.pid_file().exists());
        Ok(())
    }

    #[test]
    fn stall_timeout_stops_a_silent_fetch() -> Result<(), Box<dyn Error>> {
        let remote = FakeRemote::new("exec sleep 300")?;
        let repo = remote
            .repo
            .clone()
            .with_stall_timeout(Duration::from_secs(1));

        let started = Instant::now();
        let err = repo.fetch().err().ok_or("fetch should have timed out")?;
        assert_eq!(err.code(), GitErrorCode::NetworkTimeout, "{err}");
        assert!(started.elapsed() < Duration::from_secs(30));
        let pid = wait_for_pid(&remote.pid_file())?;
        assert_process_gone(&pid)
    }

    #[test]
    fn steady_progress_is_never_cut_off() -> Result<(), Box<dyn Error>> {
        // Prints for ~2.5 s, far longer than the 1 s stall limit, then fails normally.
        let remote = FakeRemote::new(
            "i=0\nwhile [ $i -lt 25 ]; do echo \"Receiving objects: $i%\" >&2; sleep 0.1; i=$((i+1)); done\necho 'fatal: fake remote done' >&2\nexit 1",
        )?;
        let repo = remote.repo.with_stall_timeout(Duration::from_secs(1));

        let started = Instant::now();
        let err = repo.fetch().err().ok_or("fake remote always fails")?;
        assert_ne!(err.code(), GitErrorCode::NetworkTimeout, "{err}");
        assert!(!err.is_cancelled());
        assert!(started.elapsed() >= Duration::from_secs(2));
        assert!(err.to_string().contains("fake remote done"), "{err}");
        Ok(())
    }

    #[test]
    fn background_timeout_also_stops_helpers() -> Result<(), Box<dyn Error>> {
        let remote = FakeRemote::new("exec sleep 300")?;
        let err = remote
            .repo
            .fetch_all_background(Duration::from_secs(1))
            .err()
            .ok_or("background fetch should time out")?;
        assert!(err.to_string().contains("timed out"), "{err}");
        let pid = wait_for_pid(&remote.pid_file())?;
        assert_process_gone(&pid)
    }

    /// Gives the fake repository one commit, so a push has something to send.
    fn commit_once(remote: &FakeRemote) -> Result<(), Box<dyn Error>> {
        let root = remote.temp.path().join("repo");
        let status = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                "init",
            ])
            .status()?;
        if !status.success() {
            return Err("git commit failed".into());
        }
        Ok(())
    }

    #[test]
    fn cancel_stops_a_branch_fetch_that_never_finishes() -> Result<(), Box<dyn Error>> {
        // Regression (#195): the Pilot's `fetch_branch` waited forever on a dead remote.
        let remote = FakeRemote::new("exec sleep 300")?;
        let token = GitCancelToken::new();
        let repo = remote.repo.clone().with_cancel_token(token.clone());
        let pid_file = remote.pid_file();
        let canceller = thread::spawn(move || {
            let pid = wait_for_pid(&pid_file).map_err(|err| err.to_string());
            token.cancel();
            pid
        });

        let started = Instant::now();
        let result = repo.fetch_branch("origin", "main");
        let pid = canceller.join().map_err(|_| "canceller panicked")??;

        let err = result.err().ok_or("fetch should have been cancelled")?;
        assert!(err.is_cancelled(), "unexpected error: {err}");
        assert!(started.elapsed() < Duration::from_secs(30));
        assert_process_gone(&pid)
    }

    #[test]
    fn stall_timeout_stops_a_silent_push_head_to() -> Result<(), Box<dyn Error>> {
        let remote = FakeRemote::new("exec sleep 300")?;
        commit_once(&remote)?;
        let repo = remote
            .repo
            .clone()
            .with_stall_timeout(Duration::from_secs(1));

        let started = Instant::now();
        let err = repo
            .push_head_to("origin", "pilot/1-test")
            .err()
            .ok_or("push should have timed out")?;
        assert_eq!(err.code(), GitErrorCode::NetworkTimeout, "{err}");
        assert!(started.elapsed() < Duration::from_secs(30));
        let pid = wait_for_pid(&remote.pid_file())?;
        assert_process_gone(&pid)
    }

    #[test]
    fn stall_timeout_stops_a_silent_remote_branch_delete() -> Result<(), Box<dyn Error>> {
        let remote = FakeRemote::new("exec sleep 300")?;
        let repo = remote
            .repo
            .clone()
            .with_stall_timeout(Duration::from_secs(1));

        let started = Instant::now();
        let err = repo
            .delete_remote_branch("origin/feature")
            .err()
            .ok_or("delete should have timed out")?;
        assert_eq!(err.code(), GitErrorCode::NetworkTimeout, "{err}");
        assert!(started.elapsed() < Duration::from_secs(30));
        let pid = wait_for_pid(&remote.pid_file())?;
        assert_process_gone(&pid)
    }
}
