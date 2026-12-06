use std::error::Error;
use std::path::Path;

use creso_github::MergeMethod;
use tempfile::tempdir;

use super::{IssueResult, MAX_RESULTS, PilotStore, ResultKind};
use crate::{ManualTestList, PilotSettings};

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
