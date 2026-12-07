use std::error::Error;
use std::path::Path;

use creso_github::MergeMethod;
use tempfile::tempdir;

use super::{IssueResult, MAX_RESULTS, PilotStore, ResultKind};
use crate::{ArchiveOp, ManualTestList, PilotSettings};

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
