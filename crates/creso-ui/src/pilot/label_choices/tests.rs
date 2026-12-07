use creso_github::RepoLabel;

use super::{
    filter_labels, find_label, free_text_choice, is_unknown_label, label_with_count, resolve_typed,
};

fn label(name: &str, open_issues: u64) -> RepoLabel {
    RepoLabel {
        name: name.to_owned(),
        open_issues,
    }
}

fn labels() -> Vec<RepoLabel> {
    vec![
        label("agent:blocked", 2),
        label("agent:ready", 12),
        label("bug", 1),
        label("ready-for-review", 0),
    ]
}

fn names(list: &[&RepoLabel]) -> Vec<String> {
    list.iter().map(|label| label.name.clone()).collect()
}

#[test]
fn empty_query_keeps_every_label() {
    let all = labels();
    assert_eq!(filter_labels(&all, "  ").len(), all.len());
}

#[test]
fn filter_is_case_insensitive_and_lists_prefix_matches_first() {
    let all = labels();
    assert_eq!(
        names(&filter_labels(&all, "READY")),
        ["ready-for-review", "agent:ready"]
    );
    assert_eq!(
        names(&filter_labels(&all, "agent")),
        ["agent:blocked", "agent:ready"]
    );
    assert_eq!(filter_labels(&all, "nothing").len(), 0);
}

#[test]
fn typed_names_resolve_to_the_existing_spelling() {
    let all = labels();
    assert_eq!(
        resolve_typed(&all, " Agent:Ready ").as_deref(),
        Some("agent:ready")
    );
    assert_eq!(resolve_typed(&all, " custom ").as_deref(), Some("custom"));
    assert_eq!(resolve_typed(&all, "   "), None);
    assert_eq!(find_label(&all, "BUG").map(|l| l.open_issues), Some(1));
}

#[test]
fn free_text_is_offered_only_for_new_names() {
    let all = labels();
    assert_eq!(free_text_choice(&all, " custom "), Some("custom"));
    assert_eq!(free_text_choice(&all, "agent:READY"), None);
    assert_eq!(free_text_choice(&all, ""), None);
    // A partial match still offers the typed name.
    assert_eq!(free_text_choice(&all, "agent"), Some("agent"));
}

#[test]
fn unknown_only_once_the_labels_are_loaded() {
    let all = labels();
    assert!(is_unknown_label(Some(&all), "custom"));
    assert!(!is_unknown_label(Some(&all), "Bug"));
    assert!(!is_unknown_label(None, "custom"));
}

#[test]
fn chip_text_adds_the_count_when_known() {
    assert_eq!(
        label_with_count("agent:ready", Some(12)),
        "agent:ready · 12"
    );
    assert_eq!(label_with_count("agent:ready", None), "agent:ready");
}
