//! Session lifecycle tests against a deliberately faulty extension (`tests/support/fake_session.rs`).
#![cfg(unix)]

#[path = "support/extraction.rs"]
mod extraction;

use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use creso_extensions::ExtensionError;
use creso_extensions::session::{
    CallOptions, RefreshSink, Session, SessionConfig, SessionEnd, SessionKey, SessionProgram,
    SessionRegistry,
};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

fn program() -> Result<SessionProgram, Box<dyn Error>> {
    extraction::isolate()?;
    let bytes = std::fs::read(env!("CARGO_BIN_EXE_creso-fake-session-extension"))?;
    Ok(SessionProgram::from_binary(bytes))
}

fn config(purpose: &str) -> SessionConfig {
    SessionConfig {
        required: vec!["echo".into()],
        optional: vec!["files".into(), "agents".into()],
        handshake_timeout: Duration::from_secs(60),
        close_grace: Duration::from_millis(300),
        ..SessionConfig::new(purpose)
    }
}

fn start(purpose: &str) -> Result<Session, Box<dyn Error>> {
    Ok(Session::start(&program()?, &config(purpose))?)
}

const fn soon() -> CallOptions {
    CallOptions::within(Duration::from_secs(60))
}

/// Whether the process is gone and reaped. Only Linux exposes this without extra crates.
fn reaped(process_id: u32) -> bool {
    if !cfg!(target_os = "linux") {
        return true;
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    let path = format!("/proc/{process_id}");
    while std::path::Path::new(&path).exists() {
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

#[test]
fn negotiates_and_answers_with_handles_and_revisions() -> TestResult {
    let session = start("documents")?;
    assert_eq!(session.capabilities(), ["echo", "files"]);
    assert!(session.supports("files") && !session.supports("agents"));
    let resource = session.open_handle()?;
    let handle = resource.handle();
    let options = CallOptions {
        handle: Some(handle),
        revision: Some(4),
        ..soon()
    };
    let call = session.call("echo", json!({"q": 1}), options)?;
    assert_eq!(call.revision(), Some(4));
    assert_eq!(
        call.wait()?,
        json!({"params": {"q": 1}, "handle": handle, "revision": 4})
    );
    drop(resource);
    assert_eq!(
        session.request("released", Value::Null, soon())?,
        json!([handle])
    );
    assert!(session.call("echo", Value::Null, options).is_err());
    assert!(matches!(
        session.request("missing", Value::Null, soon()),
        Err(ExtensionError::Provider(message)) if message == "unknown method"
    ));
    assert!(session.call("Bad Name", Value::Null, soon()).is_err());
    assert!(
        session
            .call("echo", Value::Null, CallOptions::within(Duration::ZERO))
            .is_err()
    );
    let process_id = session.process_id();
    session.shutdown();
    assert_eq!(session.end_reason(), Some(SessionEnd::Shutdown));
    assert!(matches!(
        session.request("echo", Value::Null, soon()),
        Err(ExtensionError::Stopped)
    ));
    assert!(reaped(process_id));
    Ok(())
}

#[test]
fn rejects_incompatible_and_broken_handshakes() -> TestResult {
    let program = program()?;
    let fails = |config: SessionConfig| Session::start(&program, &config).err();
    assert!(matches!(
        fails(config("fault.bad-version")),
        Some(ExtensionError::Incompatible(_))
    ));
    assert!(matches!(
        fails(config("fault.extra-capability")),
        Some(ExtensionError::InvalidResponse)
    ));
    assert!(matches!(
        fails(config("fault.request-first")),
        Some(ExtensionError::InvalidResponse)
    ));
    assert!(matches!(
        fails(config("fault.exit")),
        Some(ExtensionError::Exit(_) | ExtensionError::Stopped)
    ));
    let missing = SessionConfig {
        required: vec!["echo".into(), "agents".into()],
        optional: vec!["files".into()],
        ..config("documents")
    };
    assert!(
        matches!(fails(missing), Some(ExtensionError::Incompatible(message)) if message.contains("agents"))
    );
    let silent = SessionConfig {
        handshake_timeout: Duration::from_millis(300),
        ..config("fault.silent")
    };
    let started = Instant::now();
    assert!(matches!(fails(silent), Some(ExtensionError::Timeout)));
    assert!(started.elapsed() < Duration::from_secs(30));
    let duplicate = SessionConfig {
        optional: vec!["echo".into()],
        ..config("documents")
    };
    assert!(matches!(
        fails(duplicate),
        Some(ExtensionError::Provider(_))
    ));
    Ok(())
}

#[test]
fn deadlines_and_cancellation_keep_the_session_usable() -> TestResult {
    let session = start("documents")?;
    let started = Instant::now();
    let timeout = session.request(
        "wait",
        Value::Null,
        CallOptions::within(Duration::from_millis(200)),
    );
    assert!(matches!(timeout, Err(ExtensionError::Timeout)));
    assert!(started.elapsed() < Duration::from_secs(20));
    // The extension answered the cancelled `wait` late; that answer is ignored.
    assert_eq!(
        session.request("echo", json!(1), soon())?.get("params"),
        Some(&json!(1))
    );

    session.call("wait", Value::Null, soon())?.cancel();
    assert_eq!(
        session.request("echo", json!(2), soon())?.get("params"),
        Some(&json!(2))
    );

    let stubborn = session.request(
        "stubborn",
        json!(300),
        CallOptions::within(Duration::from_millis(50)),
    );
    assert!(matches!(stubborn, Err(ExtensionError::Timeout)));
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(
        session.request("echo", json!(3), soon())?.get("params"),
        Some(&json!(3))
    );
    assert!(session.is_running());
    assert_eq!(session.waiting(), 0);
    Ok(())
}

#[test]
fn a_crash_fails_waiting_requests_and_is_not_restarted() -> TestResult {
    let session = start("documents")?;
    // Requests run in order: `crash` ends the process while `wait` is still queued. It waits for the
    // file, or the process could be gone before `wait` is sent.
    let folder = tempfile::tempdir()?;
    let queued = folder.path().join("queued");
    let crash = session.call("crash", json!(queued), soon())?;
    let waiting = session.call(
        "wait",
        Value::Null,
        CallOptions::within(Duration::from_secs(20)),
    )?;
    std::fs::write(&queued, "")?;
    let started = Instant::now();
    assert!(crash.wait().is_err());
    assert!(matches!(
        waiting.wait(),
        Err(ExtensionError::Exit(_) | ExtensionError::Stopped)
    ));
    assert!(started.elapsed() < Duration::from_secs(15));
    assert!(matches!(session.end_reason(), Some(SessionEnd::Exited(_))));
    assert!(session.request("echo", Value::Null, soon()).is_err());
    assert!(reaped(session.process_id()));
    Ok(())
}

#[test]
fn protocol_violations_stop_the_process() -> TestResult {
    for method in ["garbage", "unknown-id", "huge-error"] {
        let session = start("documents")?;
        let _ = session.request(method, Value::Null, soon());
        let deadline = Instant::now() + Duration::from_secs(30);
        while session.is_running() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            matches!(session.end_reason(), Some(SessionEnd::Violation(_))),
            "{method}: {:?}",
            session.end_reason()
        );
        assert!(reaped(session.process_id()), "{method}");
    }
    Ok(())
}

#[test]
fn an_extension_that_stops_reading_makes_the_host_busy_not_blocked() -> TestResult {
    let config = SessionConfig {
        max_pending: 10_000,
        queue: 4,
        ..config("documents")
    };
    let session = Session::start(&program()?, &config)?;
    let mut held = vec![session.call(
        "stuck",
        Value::Null,
        CallOptions::within(Duration::from_secs(60)),
    )?];
    let payload = Value::from("x".repeat(64 * 1024));
    let started = Instant::now();
    let busy = loop {
        match session.call(
            "echo",
            payload.clone(),
            CallOptions::within(Duration::from_secs(60)),
        ) {
            Ok(call) => held.push(call),
            Err(error) => break error,
        }
        if held.len() > 5000 {
            return Err("the outgoing queue never filled".into());
        }
    };
    assert!(matches!(busy, ExtensionError::Busy), "{busy}");
    assert!(started.elapsed() < Duration::from_secs(10));
    // A full queue means the process stopped reading: the session stops, not just this request.
    assert_eq!(
        session.end_reason().and_then(SessionEnd::notice),
        Some("it stopped reading messages from the editor")
    );
    // Shutting down kills the process after the grace period although it reads nothing.
    let started = Instant::now();
    session.shutdown();
    assert!(started.elapsed() < Duration::from_secs(30));
    let last = held.pop().ok_or("no request")?;
    assert!(last.wait().is_err());
    assert!(reaped(session.process_id()));
    Ok(())
}

#[test]
fn uncollected_answers_never_block_other_requests() -> TestResult {
    let session = start("documents")?;
    let held = (0..40)
        .map(|index| session.call("echo", json!(index), soon()))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(
        session
            .request("echo", json!("next"), soon())?
            .get("params"),
        Some(&json!("next"))
    );
    for (index, call) in held.into_iter().enumerate() {
        assert_eq!(call.wait()?.get("params"), Some(&json!(index)));
    }
    Ok(())
}

#[test]
fn the_registry_shares_sessions_until_the_last_owner_leaves() -> TestResult {
    let program = program()?;
    let registry = SessionRegistry::default();
    let starts = AtomicUsize::new(0);
    let start = || {
        starts.fetch_add(1, Ordering::SeqCst);
        Session::start(&program, &config("documents"))
    };
    let key = SessionKey {
        window: 1,
        extension_id: "test.fake".into(),
        purpose: "documents".into(),
    };
    let first = registry.acquire(&key, start)?;
    let second = registry.acquire(&key, start)?;
    assert!(Arc::ptr_eq(&first, &second));
    let other_window = registry.acquire(
        &SessionKey {
            window: 2,
            ..key.clone()
        },
        start,
    )?;
    assert_eq!((starts.load(Ordering::SeqCst), registry.running()), (2, 2));
    let process_id = first.process_id();
    drop(first);
    assert!(second.is_running());
    drop(second);
    assert!(reaped(process_id));
    let third = registry.acquire(&key, start)?;
    assert_ne!(third.process_id(), process_id);

    // A crash keeps the key failed instead of starting the extension again for every caller,
    // also after the owner dropped the crashed session.
    let _ = third.request("crash", Value::Null, soon());
    drop(third);
    assert!(matches!(
        registry.acquire(&key, start),
        Err(ExtensionError::Stopped)
    ));
    assert_eq!(starts.load(Ordering::SeqCst), 3);

    registry.stop_extension("test.fake");
    assert!(matches!(
        other_window.end_reason(),
        Some(SessionEnd::Disabled)
    ));
    assert!(reaped(other_window.process_id()));
    let restarted = registry.acquire(&key, start)?;
    assert!(restarted.is_running());
    registry.close_window(1);
    assert_eq!(restarted.end_reason(), Some(SessionEnd::Shutdown));
    assert_eq!(registry.running(), 0);
    Ok(())
}

#[test]
fn callers_at_the_same_time_share_one_start() -> TestResult {
    let program = program()?;
    let registry = SessionRegistry::default();
    let starts = AtomicUsize::new(0);
    let key = SessionKey {
        window: 1,
        extension_id: "test.fake".into(),
        purpose: "documents".into(),
    };
    let acquire = || {
        registry.acquire(&key, || {
            starts.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(100));
            Session::start(&program, &config("documents"))
        })
    };
    let sessions = std::thread::scope(|scope| {
        // All of them run before the first one is waited for.
        let mut callers = Vec::new();
        for _ in 0..4 {
            callers.push(scope.spawn(acquire));
        }
        callers
            .into_iter()
            .map(|caller| caller.join().map_err(|_| ExtensionError::Stopped)?)
            .collect::<Result<Vec<_>, _>>()
    })?;
    assert_eq!((starts.load(Ordering::SeqCst), registry.running()), (1, 1));
    let first = sessions.first().ok_or("no session")?;
    assert!(sessions.iter().all(|session| Arc::ptr_eq(first, session)));
    Ok(())
}

#[test]
fn settings_arrive_in_the_handshake_and_after_a_change() -> TestResult {
    use creso_extensions::addons::settings::{LiveSettings, SettingContribution};
    let schema: Vec<SettingContribution> = serde_json::from_value(json!([
        {"id": "limit", "title": "Limit", "type": "number", "default": 10, "scope": "project"}
    ]))?;
    let live = LiveSettings::new("example.stats", &schema, None).ok_or("no settings")?;
    let program = program()?.with_settings(Some(live.clone()));
    let registry = SessionRegistry::default();
    let key = SessionKey {
        window: 1,
        extension_id: "example.stats".into(),
        purpose: "documents".into(),
    };
    let session = registry.acquire(&key, || Session::start(&program, &config("documents")))?;
    assert_eq!(
        session.request("settings", Value::Null, soon())?,
        json!({"limit": 10})
    );
    assert!(registry.has_session(1, "example.stats") && !registry.has_session(2, "example.stats"));
    let project = std::iter::once(("limit".to_owned(), json!(3))).collect();
    assert!(live.set_stored(std::collections::BTreeMap::new(), project));
    registry.push_settings(1, "example.stats", &live.resolve());
    assert_eq!(
        session.request("settings", Value::Null, soon())?,
        json!({"limit": 3})
    );
    Ok(())
}

#[test]
fn dialogs_progress_and_answers_reach_both_sides() -> TestResult {
    use creso_extension_api::dialog::{Answer, Dialog, Response};
    use creso_extensions::session::{Prompt, PromptSink};

    let registry = SessionRegistry::default();
    let (sender, prompts) = std::sync::mpsc::channel();
    let sender = std::sync::Mutex::new(sender);
    registry.on_prompt(PromptSink::new(move |key, prompt| {
        if let Ok(sender) = sender.lock() {
            let _ = sender.send((key.extension_id.clone(), prompt));
        }
    }));
    let key = SessionKey {
        window: 1,
        extension_id: "fake".into(),
        purpose: "documents".into(),
    };
    let program = program()?;
    let session = registry.acquire(&key, || Session::start(&program, &config("documents")))?;
    let next = || prompts.recv_timeout(Duration::from_secs(60));

    session.request("ask", Value::Null, soon())?;
    let (extension, prompt) = next()?;
    assert_eq!(extension, "fake");
    assert!(
        matches!(prompt, Prompt::Dialog { dialog: Dialog::Pick(pick), handle: None } if pick.token == "choose")
    );
    let answer = Answer::new("choose", Response::picked(vec!["a".into()]));
    registry.answer(&key, answer.clone())?;
    assert_eq!(
        session.request("answers", Value::Null, soon())?,
        json!([answer])
    );

    // A dialog for an open document names its handle, so the host can answer it as input.
    session.request("ask-document", Value::Null, soon())?;
    assert!(matches!(
        next()?.1,
        Prompt::Dialog {
            handle: Some(creso_extension_api::session::Handle(3)),
            ..
        }
    ));

    let running = session.call("progress", Value::Null, soon())?;
    let Prompt::Progress(progress) = next()?.1 else {
        return Err("expected progress".into());
    };
    assert_eq!(
        (progress.request, progress.percent),
        (running.id(), Some(10))
    );
    // The second update came within the rate limit and was dropped.
    registry.cancel_request(&key, running.id());
    assert!(matches!(running.wait(), Err(ExtensionError::Cancelled)));
    assert_eq!(
        next()?.1,
        Prompt::Done {
            request: progress.request
        }
    );

    // An invalid dialog is dropped and the session keeps running; its end reaches the sink.
    session.request("bad-dialog", Value::Null, soon())?;
    assert!(session.is_running());
    session.close();
    assert_eq!(next()?.1, Prompt::Ended);
    assert!(registry.answer(&key, answer).is_err());
    Ok(())
}

#[test]
fn executables_are_extracted_into_the_test_directory() -> TestResult {
    // The program owns the extracted file and deletes it when dropped, so it must outlive the
    // check (other tests' files may or may not be there at the same time).
    let program = program()?;
    let session = Session::start(&program, &config("documents"))?;
    let directory = extraction::directory();
    let extracted = std::fs::read_dir(&directory)?
        .filter_map(Result::ok)
        .any(|entry| entry.file_name().to_string_lossy().starts_with("ext-"));
    assert!(extracted, "nothing extracted into {}", directory.display());
    assert!(session.is_running());
    Ok(())
}

fn wait_until_stopped(session: &Session, limit: Duration) {
    let deadline = Instant::now() + limit;
    while session.is_running() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_short_refresh_burst_is_throttled_and_the_session_survives() -> TestResult {
    let session = start("documents")?;
    let seen = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&seen);
    session.on_refresh(RefreshSink::new(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    session.request("refresh-flood", json!(1500), soon())?;
    assert!(session.request("echo", Value::Null, soon()).is_ok());
    let delivered = seen.load(Ordering::SeqCst);
    // At most 20 per second window; the 1.5 s burst spans two or three windows.
    assert!(
        (1..=60).contains(&delivered),
        "{delivered} refreshes got through"
    );
    assert!(session.is_running());
    Ok(())
}

#[test]
fn a_sustained_refresh_flood_stops_the_session() -> TestResult {
    let session = start("documents")?;
    let seen = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&seen);
    session.on_refresh(RefreshSink::new(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    let _ = session.call(
        "refresh-flood",
        json!(30_000),
        CallOptions::within(Duration::from_secs(60)),
    )?;
    wait_until_stopped(&session, Duration::from_secs(20));
    assert_eq!(
        session.end_reason().and_then(SessionEnd::notice),
        Some("it kept requesting refreshes faster than allowed")
    );
    // About 20 per second for the 10 seconds before it stopped.
    assert!(seen.load(Ordering::SeqCst) <= 20 * 12);
    assert!(session.request("echo", Value::Null, soon()).is_err());
    assert!(reaped(session.process_id()));
    Ok(())
}

#[test]
fn a_sustained_dialog_flood_stops_the_session() -> TestResult {
    let session = start("documents")?;
    let _ = session.call(
        "dialog-flood",
        json!(30_000),
        CallOptions::within(Duration::from_secs(60)),
    )?;
    wait_until_stopped(&session, Duration::from_secs(20));
    assert_eq!(
        session.end_reason().and_then(SessionEnd::notice),
        Some("it kept showing dialogs or progress faster than allowed")
    );
    assert!(reaped(session.process_id()));
    Ok(())
}

#[test]
fn oversized_replies_fail_the_request_and_huge_ones_stop_the_session() -> TestResult {
    let session = start("documents")?;
    assert!(matches!(
        session.request("big-reply", Value::Null, soon()),
        Err(ExtensionError::Provider(_))
    ));
    assert!(session.is_running());
    assert!(session.request("echo", Value::Null, soon()).is_ok());
    let _ = session.request("huge-reply", Value::Null, soon());
    wait_until_stopped(&session, Duration::from_secs(5));
    assert_eq!(
        session.end_reason().and_then(SessionEnd::notice),
        Some("it sent a reply above the size limit")
    );
    assert!(reaped(session.process_id()));
    Ok(())
}
