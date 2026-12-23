use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;

use tempfile::tempdir;

use super::{
    RETAINED_REASON, ResumePoint, STOPPED_REASON, StoppedRun, holds_work, stop_resume_point,
};
use crate::PilotStore;

fn run<'a>(chat_id: Option<&'a str>, limited: &'a [Option<String>]) -> StoppedRun<'a> {
    StoppedRun {
        reason: STOPPED_REASON,
        chat_id,
        limited_chats: limited,
        interrupted: false,
        resume: None,
    }
}

#[test]
fn a_run_without_an_agent_is_not_kept() {
    assert_eq!(stop_resume_point(&run(None, &[None, None])), None);
}

#[test]
fn the_working_chat_is_kept() {
    let point = stop_resume_point(&run(Some("chat-1"), &[None]));
    assert_eq!(
        point,
        Some(ResumePoint {
            chat_id: Some(String::from("chat-1")),
            reason: String::from(STOPPED_REASON),
        })
    );
}

#[test]
fn a_run_waiting_for_a_usage_limit_counts_as_started() {
    // The only provider hit its limit: no chat works now, the limited chat is kept.
    let limited = [None, Some(String::from("limited"))];
    let point = stop_resume_point(&run(None, &limited));
    assert_eq!(
        point.and_then(|point| point.chat_id).as_deref(),
        Some("limited")
    );
    // A chat working now wins over the limited one.
    let point = stop_resume_point(&run(Some("now"), &limited));
    assert_eq!(
        point.and_then(|point| point.chat_id).as_deref(),
        Some("now")
    );
}

#[test]
fn an_interrupted_run_is_kept_without_a_chat() {
    let stopped = StoppedRun {
        interrupted: true,
        ..run(None, &[None])
    };
    let point = stop_resume_point(&stopped);
    assert_eq!(
        point.as_ref().map(|point| point.chat_id.clone()),
        Some(None)
    );
}

#[test]
fn a_stopped_retry_keeps_its_reason_and_newest_chat() {
    let earlier = ResumePoint {
        chat_id: Some(String::from("old")),
        reason: String::from("Checks failed."),
    };
    let stopped = StoppedRun {
        resume: Some(&earlier),
        ..run(None, &[None])
    };
    assert_eq!(stop_resume_point(&stopped), Some(earlier.clone()));
    let stopped = StoppedRun {
        resume: Some(&earlier),
        ..run(Some("new"), &[None])
    };
    let point = stop_resume_point(&stopped);
    assert_eq!(
        point.as_ref().and_then(|p| p.chat_id.as_deref()),
        Some("new")
    );
    assert_eq!(point.map(|p| p.reason).as_deref(), Some("Checks failed."));
}

#[test]
fn work_is_uncommitted_changes_or_commits_ahead() {
    assert!(!holds_work(false, 0));
    assert!(holds_work(true, 0));
    assert!(holds_work(false, 2));
}

#[test]
fn resume_points_survive_a_restart() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let store = PilotStore::in_base(temp.path(), Path::new("/p"));
    assert!(store.load_resume_points()?.is_empty());
    let mut points = BTreeMap::new();
    points.insert(
        7,
        ResumePoint {
            chat_id: Some(String::from("chat-7")),
            reason: String::from(STOPPED_REASON),
        },
    );
    points.insert(
        9,
        ResumePoint {
            chat_id: None,
            reason: String::from(RETAINED_REASON),
        },
    );
    store.save_resume_points(&points)?;
    let reopened = PilotStore::in_base(temp.path(), Path::new("/p"));
    assert_eq!(reopened.load_resume_points()?, points);
    store.save_resume_points(&BTreeMap::new())?;
    assert!(store.load_resume_points()?.is_empty());
    Ok(())
}
