use std::error::Error;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use creso_github::MergeMethod;
use tempfile::tempdir;

use super::{IssueResult, MAX_RESULTS, PilotStore, ResultKind, StoreError};
use crate::{ArchiveOp, EnvVar, ManualTestList, ManualTestOp, PilotSettings};

#[test]
fn folder_name_is_stable_and_outside_the_project() {
    let a = PilotStore::in_base(Path::new("/data"), Path::new("/code/My App"));
    let b = PilotStore::in_base(Path::new("/data"), Path::new("/code/My App"));
    let other = PilotStore::in_base(Path::new("/data"), Path::new("/other/My App"));
    assert_eq!(a, b);
    assert_ne!(a, other);
    assert!(a.dir().starts_with("/data"));
    assert!(a.dir().to_string_lossy().contains("My_App-"));
}

#[test]
fn settings_round_trip_and_missing_means_none() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let store = PilotStore::in_base(temp.path(), Path::new("/p"));
    assert_eq!(store.load_settings()?, None);
    let settings = PilotSettings {
        retry_minutes: 9,
        ..PilotSettings::default()
    };
    store.save_settings(&settings)?;
    assert_eq!(store.load_settings()?, Some(settings));
    Ok(())
}

#[test]
fn workflow_file_overrides_the_default_until_reset() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let store = PilotStore::in_base(temp.path(), Path::new("/p"));
    assert_eq!(store.load_workflow()?, None);
    let path = store.ensure_workflow_file()?;
    // A fresh file holds the default, which counts as an edited prompt from now on.
    assert_eq!(
        store.load_workflow()?.as_deref(),
        Some(crate::DEFAULT_WORKFLOW)
    );
    std::fs::write(&path, "Custom {issue_number}")?;
    store.ensure_workflow_file()?;
    assert_eq!(
        store.load_workflow()?.as_deref(),
        Some("Custom {issue_number}")
    );
    std::fs::write(&path, "  \n")?;
    assert_eq!(store.load_workflow()?, None);
    store.reset_workflow()?;
    store.reset_workflow()?;
    assert!(!path.exists());
    Ok(())
}

#[test]
fn results_are_capped() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let store = PilotStore::in_base(temp.path(), Path::new("/p"));
    for issue in 0..(MAX_RESULTS as u64 + 5) {
        store.append_result(IssueResult {
            issue,
            title: String::new(),
            kind: ResultKind::Failed,
            url: None,
            detail: String::new(),
            provider: None,
            finished_at: issue,
            chat_id: None,
        })?;
    }
    let results = store.load_results()?;
    assert_eq!(results.len(), MAX_RESULTS);
    assert_eq!(results.first().map(|r| r.issue), Some(5));
    Ok(())
}

#[test]
fn manual_tests_and_merge_method_persist() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let store = PilotStore::in_base(temp.path(), Path::new("/p"));
    assert_eq!(store.load_manual_tests()?.entries.len(), 0);
    let mut list = ManualTestList::default();
    list.append_section("## #1 One\n1. step", "#1");
    store.save_manual_tests(&list)?;
    assert_eq!(
        store.load_manual_tests()?,
        ManualTestList::parse(&list.render())
    );
    assert_eq!(store.merge_method(), None);
    store.save_merge_method(MergeMethod::Rebase)?;
    assert_eq!(store.merge_method(), Some(MergeMethod::Rebase));
    Ok(())
}

fn finished(issue: u64, kind: ResultKind) -> IssueResult {
    IssueResult {
        issue,
        title: format!("Issue {issue}"),
        kind,
        url: Some(format!("https://example.com/{issue}")),
        detail: String::from("detail"),
        provider: None,
        finished_at: issue * 10,
        chat_id: None,
    }
}

#[test]
fn old_results_without_an_archive_load_as_an_empty_archive() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let store = PilotStore::in_base(temp.path(), Path::new("/p"));
    std::fs::create_dir_all(store.dir())?;
    // A `results.json` written before archiving existed.
    std::fs::write(
        store.dir().join("results.json"),
        r#"[{"issue":1,"title":"One","kind":"merged","finished_at":5}]"#,
    )?;
    assert_eq!(store.load_archive()?, Vec::new());
    let (results, archive) =
        store.update_archive(&ArchiveOp::Restore(finished(1, ResultKind::Merged)))?;
    assert_eq!(results.len(), 1);
    assert_eq!(archive.len(), 0);
    assert!(!store.dir().join("results-archive.json").exists());
    Ok(())
}

#[test]
fn archived_results_persist_and_can_be_restored() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let store = PilotStore::in_base(temp.path(), Path::new("/p"));
    let failed = finished(1, ResultKind::Failed);
    let merged = finished(2, ResultKind::Merged);
    store.append_result(failed.clone())?;
    store.append_result(merged.clone())?;

    let (results, archive) = store.update_archive(&ArchiveOp::Archive(vec![failed.clone()]))?;
    assert_eq!(results, vec![merged.clone()]);
    assert_eq!(archive, vec![failed.clone()]);
    // A fresh handle (app restart) reads the same state.
    let reopened = PilotStore::in_base(temp.path(), Path::new("/p"));
    assert_eq!(reopened.load_results()?, vec![merged.clone()]);
    assert_eq!(reopened.load_archive()?, vec![failed.clone()]);

    let (results, archive) = reopened.update_archive(&ArchiveOp::Restore(failed.clone()))?;
    assert_eq!(results, vec![failed, merged]);
    assert_eq!(archive.len(), 0);
    assert_eq!(reopened.load_archive()?, Vec::new());
    Ok(())
}

fn unpack_join<T>(result: thread::Result<T>) -> Result<T, Box<dyn Error>> {
    result.map_err(|_| io::Error::other("worker thread panicked").into())
}

#[test]
fn concurrent_settings_saves_never_fail_or_corrupt() -> Result<(), Box<dyn Error>> {
    const ITERATIONS: u32 = 500;

    let temp = tempdir()?;
    let store = PilotStore::in_base(temp.path(), Path::new("/p"));
    let reopened = PilotStore::in_base(temp.path(), Path::new("/p"));
    assert!(reopened.load_settings()?.is_none());
    store.save_settings(&PilotSettings::default())?;

    let done = AtomicBool::new(false);
    let reads = thread::scope(|scope| -> Result<usize, Box<dyn Error>> {
        let reader = scope.spawn(|| -> Result<usize, StoreError> {
            let mut count = 0_usize;
            while !done.load(Ordering::Acquire) {
                let loaded = reopened.load_settings()?;
                assert!(loaded.is_some());
                count += 1;
            }
            let loaded = reopened.load_settings()?;
            assert!(loaded.is_some());
            count += 1;
            Ok(count)
        });

        let writer_a = scope.spawn(|| -> Result<(), StoreError> {
            for i in 0..ITERATIONS {
                let settings = PilotSettings {
                    pickup_label: format!("a-{i}"),
                    retry_minutes: i + 1,
                    notifications: i.is_multiple_of(2),
                    ..PilotSettings::default()
                };
                store.save_settings(&settings)?;
            }
            Ok(())
        });

        let writer_b = scope.spawn(|| -> Result<(), StoreError> {
            for i in 0..ITERATIONS {
                let settings = PilotSettings {
                    pickup_label: format!("b-{i}"),
                    base_branch: Some(format!("release/{i}")),
                    retry_minutes: 10_000 + i,
                    full_auto_confirmed: !i.is_multiple_of(2),
                    env: vec![
                        EnvVar {
                            key: String::from("CARGO_TARGET_DIR"),
                            value: format!("{{project}}/target-{i}"),
                        },
                        EnvVar {
                            key: String::from("RUST_LOG"),
                            value: String::from("info,creso_pilot=debug"),
                        },
                    ],
                    ..PilotSettings::default()
                };
                store.save_settings(&settings)?;
            }
            Ok(())
        });

        let res_a = writer_a.join();
        let res_b = writer_b.join();
        done.store(true, Ordering::Release);
        let read_count = unpack_join(reader.join())??;
        unpack_join(res_a)??;
        unpack_join(res_b)??;
        Ok(read_count)
    })?;

    assert!(reads > 0);
    assert!(store.load_settings()?.is_some());

    let mut entries = Vec::new();
    for entry in std::fs::read_dir(store.dir())? {
        entries.push(entry?.file_name());
    }
    assert_eq!(entries, vec![std::ffi::OsString::from("settings.json")]);
    Ok(())
}

#[test]
fn concurrent_manual_test_updates_keep_every_append() -> Result<(), Box<dyn Error>> {
    const PER_THREAD: usize = 25;

    let temp = tempdir()?;
    let store = PilotStore::in_base(temp.path(), Path::new("/p"));

    thread::scope(|scope| -> Result<(), Box<dyn Error>> {
        let first = scope.spawn(|| -> Result<(), StoreError> {
            for i in 0..PER_THREAD {
                store.update_manual_tests(&ManualTestOp::Append {
                    section: format!("## #{} First {i}\n1. check", i + 1),
                    fallback_heading: format!("#{}", i + 1),
                })?;
            }
            Ok(())
        });
        let second = scope.spawn(|| -> Result<(), StoreError> {
            for i in 0..PER_THREAD {
                store.update_manual_tests(&ManualTestOp::Append {
                    section: format!("## #{} Second {i}\n1. check", 100 + i),
                    fallback_heading: format!("#{}", 100 + i),
                })?;
            }
            Ok(())
        });

        let res_first = first.join();
        let res_second = second.join();
        unpack_join(res_first)??;
        unpack_join(res_second)??;
        Ok(())
    })?;

    let list = store.load_manual_tests()?;
    assert_eq!(list.entries.len(), PER_THREAD * 2);
    Ok(())
}

#[test]
fn damaged_files_are_errors_and_stay_as_they_are() -> Result<(), Box<dyn Error>> {
    const DAMAGED: &str = "[{\"issue\": 7, \"title\"";
    let temp = tempdir()?;
    let store = PilotStore::in_base(temp.path(), Path::new("/p"));
    store.append_result(finished(1, ResultKind::Merged))?;
    let file = |name: &str| store.dir().join(name);

    std::fs::write(file("results-archive.json"), DAMAGED)?;
    assert!(matches!(store.load_archive(), Err(StoreError::Json(_))));
    // Archiving must not replace the entries that could not be read.
    let archived = store.update_archive(&ArchiveOp::Archive(vec![finished(1, ResultKind::Merged)]));
    assert!(matches!(archived, Err(StoreError::Json(_))));
    assert_eq!(store.load_results()?.len(), 1);

    std::fs::write(file("results.json"), DAMAGED)?;
    let appended = store.append_result(finished(2, ResultKind::Failed));
    assert!(matches!(appended, Err(StoreError::Json(_))));

    std::fs::write(file("settings.json"), DAMAGED)?;
    assert!(matches!(store.load_settings(), Err(StoreError::Json(_))));

    // Only a preference: the dialog starts with the default method again.
    std::fs::write(file("github.json"), DAMAGED)?;
    assert_eq!(store.merge_method(), None);

    for name in [
        "results-archive.json",
        "results.json",
        "settings.json",
        "github.json",
    ] {
        assert_eq!(std::fs::read_to_string(file(name))?, DAMAGED, "{name}");
    }
    Ok(())
}
