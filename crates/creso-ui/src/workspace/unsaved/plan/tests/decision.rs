//! Tests of the Save or Discard decision before a window closes, the app quits, or the project
//! switches.

use super::super::{
    LeaveReason, SaveProgress, TabContent, needs_backup, needs_save_decision,
    save_decision_buttons, save_decision_text, save_progress,
};

#[test]
fn dirty_tabs_without_a_backup_need_a_decision() {
    assert!(needs_save_decision(true, TabContent::Viewer), "PDF edits");
    assert!(
        needs_save_decision(true, TabContent::Extension),
        "extension"
    );
    assert!(!needs_save_decision(true, TabContent::Text), "backed up");
    assert!(!needs_save_decision(true, TabContent::Preview), "preview");
    assert!(!needs_save_decision(false, TabContent::Viewer), "saved");
    assert!(!needs_save_decision(false, TabContent::Extension), "saved");
}

/// Regression test for #311: every dirty tab is either backed up or asked about, never both.
#[test]
fn every_dirty_tab_is_backed_up_or_asked_about() {
    for content in [TabContent::Text, TabContent::Viewer, TabContent::Extension] {
        assert!(
            needs_backup(true, content) ^ needs_save_decision(true, content),
            "{content:?}"
        );
    }
}

#[test]
fn the_dialog_names_the_action_and_the_files() {
    let (title, detail) = save_decision_text(LeaveReason::Quit, &["a.pdf".into()]);
    assert_eq!(title, "Save changes before quitting?");
    assert!(detail.starts_with("“a.pdf” has changes that are not saved."));

    let (title, detail) =
        save_decision_text(LeaveReason::SwitchProject, &["a.pdf".into(), "Note".into()]);
    assert_eq!(title, "Save changes before switching projects?");
    assert!(detail.contains("• a.pdf\n• Note"));

    let (title, _) = save_decision_text(LeaveReason::CloseWindow, &["a.pdf".into()]);
    assert_eq!(title, "Save changes before closing the window?");
    assert_eq!(
        save_decision_buttons(LeaveReason::Quit),
        ("Save", "Discard")
    );
}

/// Regression test for #350: deleting files with unsaved edits asks first, with its own buttons.
#[test]
fn the_delete_dialog_offers_save_and_discard_and_delete() {
    let (title, detail) = save_decision_text(LeaveReason::Delete, &["lib.rs".into()]);
    assert_eq!(title, "Save changes before deleting?");
    assert!(detail.contains("Undo brings them back"));
    assert_eq!(
        save_decision_buttons(LeaveReason::Delete),
        ("Save & Delete", "Discard & Delete")
    );
}

#[test]
fn long_lists_count_the_rest() {
    let names: Vec<String> = (0..11).map(|n| format!("f{n}.pdf")).collect();
    let (_, detail) = save_decision_text(LeaveReason::Quit, &names);
    assert!(detail.contains("• f7.pdf"));
    assert!(!detail.contains("f8.pdf"));
    assert!(detail.contains("and 3 more"));
}

#[test]
fn a_save_continues_only_when_everything_is_saved() {
    assert_eq!(save_progress(false, false, false), SaveProgress::Saved);
    assert_eq!(save_progress(false, true, true), SaveProgress::Saved);
    assert_eq!(save_progress(true, true, false), SaveProgress::Wait);
    assert_eq!(save_progress(true, false, false), SaveProgress::Failed);
    assert_eq!(save_progress(true, true, true), SaveProgress::Failed);
}
