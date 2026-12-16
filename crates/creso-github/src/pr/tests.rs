use std::error::Error;

use proptest::prelude::*;

use super::{
    CheckState, MergeMethod, OPEN_PR_LIST_LIMIT, PullRequestState, PullRequestSummary, ReviewState,
    open_pr_list_is_truncated, parse_pr_detail, parse_pr_list, rollup_checks,
};

const LIST_JSON: &str = r#"[
  {"author":{"login":"octo","name":"Octo"},"baseRefName":"main","headRefName":"feature/x",
   "isDraft":true,"number":12,"reviewDecision":"CHANGES_REQUESTED",
   "statusCheckRollup":[
     {"__typename":"CheckRun","name":"lint","status":"COMPLETED","conclusion":"SUCCESS"},
     {"__typename":"CheckRun","name":"test","status":"IN_PROGRESS","conclusion":""}
   ],
   "title":"Add x","updatedAt":"2026-12-01T10:00:00Z","url":"https://github.com/o/r/pull/12","state":"OPEN"},
  {"author":null,"baseRefName":"main","headRefName":"fix","isDraft":false,"number":13,
   "reviewDecision":"","statusCheckRollup":[],"title":"Fix","updatedAt":"","url":"","state":"MERGED"}
]"#;

#[test]
fn parses_list_rows_with_check_and_review_state() -> Result<(), Box<dyn Error>> {
    let prs = parse_pr_list(LIST_JSON)?;
    assert_eq!(prs.len(), 2);
    let first = prs.first().ok_or("missing first PR")?;
    assert_eq!(first.number, 12);
    assert_eq!(first.author, "octo");
    assert_eq!(first.head, "feature/x");
    assert!(first.is_draft);
    assert_eq!(first.checks, CheckState::Pending);
    assert_eq!(first.review, ReviewState::ChangesRequested);
    assert_eq!(first.state, PullRequestState::Open);
    let second = prs.get(1).ok_or("missing second PR")?;
    assert_eq!(second.author, "ghost");
    assert_eq!(second.checks, CheckState::None);
    assert_eq!(second.review, ReviewState::None);
    assert_eq!(second.state, PullRequestState::Merged);
    Ok(())
}

#[test]
fn status_contexts_and_failed_runs_map_to_failing() -> Result<(), Box<dyn Error>> {
    let json = r#"[{"number":1,"statusCheckRollup":[
        {"__typename":"StatusContext","context":"ci/legacy","state":"SUCCESS"},
        {"__typename":"CheckRun","name":"build","status":"COMPLETED","conclusion":"TIMED_OUT"}
    ]}]"#;
    let prs = parse_pr_list(json)?;
    assert_eq!(prs.first().map(|pr| pr.checks), Some(CheckState::Failing));
    Ok(())
}

#[test]
fn parses_detail_with_reviews_comments_files_and_inline_comments() -> Result<(), Box<dyn Error>> {
    let json = r#"{"number":5,"title":"T","author":{"login":"a"},"headRefName":"h","baseRefName":"b",
      "isDraft":false,"reviewDecision":"APPROVED","url":"u","updatedAt":"","state":"OPEN",
      "body":"Hello **world**","mergeable":"MERGEABLE",
      "statusCheckRollup":[{"__typename":"CheckRun","name":"ci","status":"COMPLETED",
        "conclusion":"SKIPPED","detailsUrl":"https://ci"}],
      "reviews":[
        {"author":{"login":"r1"},"state":"APPROVED","body":"","submittedAt":"2026-01-01T00:00:00Z"},
        {"author":{"login":"r2"},"state":"COMMENTED","body":"","submittedAt":null},
        {"author":{"login":"r3"},"state":"COMMENTED","body":"nit","submittedAt":"x"}],
      "comments":[{"author":{"login":"c"},"body":"thanks","createdAt":"t"}],
      "files":[{"path":"src/lib.rs","additions":3,"deletions":1}]}"#;
    let inline = r#"[{"user":{"login":"r3"},"body":"rename","path":"src/lib.rs","line":null,
      "original_line":7,"created_at":"t2"}]"#;
    let detail = parse_pr_detail(json, Some(inline))?;
    assert_eq!(detail.summary.review, ReviewState::Approved);
    assert_eq!(detail.summary.checks, CheckState::Passing);
    assert_eq!(detail.body, "Hello **world**");
    assert_eq!(detail.checks.len(), 1);
    assert_eq!(
        detail.checks.first().and_then(|c| c.url.as_deref()),
        Some("https://ci")
    );
    // Empty "COMMENTED" reviews carry nothing and are dropped.
    assert_eq!(detail.reviews.len(), 2);
    assert_eq!(detail.comments.len(), 2);
    assert_eq!(
        detail.comments.get(1).and_then(|c| c.location.clone()),
        Some((String::from("src/lib.rs"), Some(7)))
    );
    assert_eq!(detail.files.first().map(|f| f.additions), Some(3));
    assert_eq!(detail.mergeable, "MERGEABLE");
    Ok(())
}

#[test]
fn detail_without_inline_comments_still_parses() -> Result<(), Box<dyn Error>> {
    let detail = parse_pr_detail(r#"{"number":9}"#, None)?;
    assert_eq!(detail.summary.number, 9);
    assert_eq!(detail.comments.len(), 0);
    Ok(())
}

#[test]
fn branch_names_are_encoded_for_rest_paths() {
    assert_eq!(super::commands::encode_ref("feature/x-1"), "feature/x-1");
    assert_eq!(super::commands::encode_ref("fix#2 a"), "fix%232%20a");
}

#[test]
fn fork_flag_is_parsed() -> Result<(), Box<dyn Error>> {
    let prs = parse_pr_list(r#"[{"number":3,"isCrossRepository":true}]"#)?;
    assert!(prs.first().is_some_and(|pr| pr.is_cross_repository));
    Ok(())
}

#[test]
fn merge_methods_map_to_gh_flags() {
    assert_eq!(MergeMethod::default(), MergeMethod::Squash);
    let flags: Vec<_> = MergeMethod::ALL.iter().map(|m| m.flag()).collect();
    assert_eq!(flags, ["--squash", "--merge", "--rebase"]);
}

#[test]
fn open_pr_list_truncation_matches_limit() {
    let summary = |number: u64| PullRequestSummary {
        number,
        title: String::new(),
        author: String::new(),
        head: String::new(),
        base: String::new(),
        is_draft: false,
        checks: CheckState::None,
        review: ReviewState::None,
        url: String::new(),
        updated_at: String::new(),
        state: PullRequestState::Open,
        is_cross_repository: false,
    };
    let limit = u64::try_from(OPEN_PR_LIST_LIMIT).unwrap_or(100);
    let below: Vec<_> = (1..limit).map(summary).collect();
    let at_limit: Vec<_> = (1..=limit).map(summary).collect();
    assert!(!open_pr_list_is_truncated(&below));
    assert!(open_pr_list_is_truncated(&at_limit));
}

fn any_state() -> impl Strategy<Value = CheckState> {
    prop_oneof![
        Just(CheckState::None),
        Just(CheckState::Pending),
        Just(CheckState::Passing),
        Just(CheckState::Failing),
    ]
}

proptest! {
    #[test]
    fn rollup_is_order_independent_and_failure_dominates(
        states in proptest::collection::vec(any_state(), 0..12)
    ) {
        let forward = rollup_checks(states.iter().copied());
        let backward = rollup_checks(states.iter().rev().copied());
        prop_assert_eq!(forward, backward);
        if states.contains(&CheckState::Failing) {
            prop_assert_eq!(forward, CheckState::Failing);
        } else if states.contains(&CheckState::Pending) {
            prop_assert_eq!(forward, CheckState::Pending);
        } else if states.contains(&CheckState::Passing) {
            prop_assert_eq!(forward, CheckState::Passing);
        } else {
            prop_assert_eq!(forward, CheckState::None);
        }
    }
}
