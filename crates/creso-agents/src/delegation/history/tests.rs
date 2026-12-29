use super::super::book::{outcome, tests::entry};
use super::*;

fn finish(book: &mut DelegationBook, id: u64, status: DelegationStatus) -> Option<String> {
    let run = book.take(id)?;
    let mut result = outcome(
        &run.target,
        status,
        (None, vec![String::from("src/lib.rs")]),
        None,
    );
    result.details.run_id = id;
    book.overlap(&run, &mut result);
    book.complete(run, result, true, Instant::now(), &|_| Vec::new())
}

fn parallel() -> DelegationBook {
    let mut book = DelegationBook::default();
    for id in 1..=2 {
        book.insert(entry(id, id, "chat", "call"));
    }
    book
}

#[test]
fn wait_any_then_timeout_does_not_swallow_future_wakes() {
    let mut book = parallel();
    let (tx, rx) = async_channel::bounded(1);
    let wait = book.wait(
        vec![1, 2],
        WaitMode::Any,
        LIFETIME,
        tx,
        Instant::now(),
        &|_| Vec::new(),
    );
    assert!(wait.is_some());
    assert!(rx.try_recv().is_err());
    assert!(finish(&mut book, 1, DelegationStatus::Completed).is_none());
    let result = rx.try_recv().ok().and_then(Result::ok);
    assert_eq!(
        result
            .as_ref()
            .and_then(|v| v.pointer("/runs/1/status"))
            .and_then(Value::as_str),
        Some("running")
    );
    let (tx, rx) = async_channel::bounded(1);
    if let Some(wait) = book.wait(
        vec![1, 2],
        WaitMode::All,
        LIFETIME,
        tx,
        Instant::now(),
        &|_| Vec::new(),
    ) {
        book.answer_wait(wait, Instant::now(), &|_| vec![String::from("search")]);
    }
    assert!(rx.try_recv().is_ok_and(|v| {
        v.is_ok_and(|v| v.pointer("/runs/1/tool_calls/0") == Some(&json!("search")))
    }));
    let wake = finish(&mut book, 2, DelegationStatus::Completed);
    assert!(wake.is_some_and(|s| s.contains("#2 completed") && !s.contains("#1")));
}

#[test]
fn all_includes_stopped_results_and_suppresses_wakes() {
    let mut book = parallel();
    let (tx, rx) = async_channel::bounded(1);
    book.wait(
        vec![1, 2],
        WaitMode::All,
        LIFETIME,
        tx,
        Instant::now(),
        &|_| Vec::new(),
    );
    assert!(finish(&mut book, 1, DelegationStatus::Cancelled).is_none());
    assert!(rx.try_recv().is_err());
    assert!(finish(&mut book, 2, DelegationStatus::Failed).is_none());
    assert!(
        rx.try_recv().is_ok_and(
            |v| v.is_ok_and(|v| v.pointer("/runs/0/status") == Some(&json!("cancelled")))
        )
    );
    assert_eq!(book.release(1), None);
    assert_eq!(book.release(2), None);
    assert!(book.can_start(1));
}

#[test]
fn wake_groups_completions_but_failure_wakes_early() {
    let mut book = parallel();
    assert!(finish(&mut book, 1, DelegationStatus::Completed).is_none());
    assert!(
        finish(&mut book, 2, DelegationStatus::Completed)
            .is_some_and(|s| s.contains("#1 completed, #2 completed"))
    );
    let mut book = parallel();
    assert!(
        finish(&mut book, 1, DelegationStatus::Failed).is_some_and(|s| s.contains("#1 failed"))
    );
}

#[test]
fn overlap_and_results_are_scoped_to_concurrent_runs_of_one_chat() {
    let mut book = parallel();
    book.insert(entry(3, 3, "other", "call"));
    for id in 1..=3 {
        finish(&mut book, id, DelegationStatus::Completed);
    }
    book.insert(entry(4, 4, "chat", "call"));
    finish(&mut book, 4, DelegationStatus::Completed);
    for id in 1..=4 {
        let files = book.status(id, Instant::now(), &|_| Vec::new());
        assert_eq!(
            files.get("overlap"),
            Some(&if id <= 2 {
                json!(["src/lib.rs"])
            } else {
                json!([])
            })
        );
    }
    assert!(!book.owned(3, Path::new("/repo"), "chat"));
    assert!(!book.owned(1, Path::new("/elsewhere"), "chat"));
}

#[test]
fn session_can_be_claimed_once_before_expiry_or_chat_close()
-> Result<(), Box<dyn std::error::Error>> {
    let mut book = parallel();
    finish(&mut book, 1, DelegationStatus::Completed);
    finish(&mut book, 2, DelegationStatus::Completed);
    let run = book.history.finished.get(&1).ok_or("missing")?;
    assert!(run.can_continue(run.ended));
    assert!(!run.can_continue(run.ended + LIFETIME));
    assert_eq!(book.release(1), Some(1));
    assert_eq!(book.release(1), None);
    assert_eq!(
        book.remove_closed(Path::new("/repo"), |_| false),
        vec![(2, 2)]
    );
    assert!(book.history.finished.is_empty());
    Ok(())
}
