use creso_github::{
    CheckState, PullRequestDetail, PullRequestState, PullRequestSummary, ReviewState,
};

use super::{Loadable, PrViewModel, Tone, short_date, summary_badges};

fn pr(number: u64) -> PullRequestSummary {
    PullRequestSummary {
        number,
        title: format!("PR {number}"),
        author: String::from("octo"),
        head: String::from("feature"),
        base: String::from("main"),
        is_draft: false,
        checks: CheckState::None,
        review: ReviewState::None,
        url: String::new(),
        updated_at: String::from("2026-12-05T10:00:00Z"),
        state: PullRequestState::Open,
        is_cross_repository: false,
    }
}

fn detail(number: u64) -> PullRequestDetail {
    PullRequestDetail {
        summary: pr(number),
        body: String::new(),
        checks: Vec::new(),
        reviews: Vec::new(),
        comments: Vec::new(),
        files: Vec::new(),
        mergeable: String::new(),
    }
}

#[test]
fn stale_list_replies_are_dropped() {
    let mut model = PrViewModel::default();
    let first = model.begin_list();
    assert!(model.list.is_loading());
    let second = model.begin_list();
    assert!(!model.apply_list(first, Ok(vec![pr(1)])));
    assert!(model.apply_list(second, Ok(vec![pr(2)])));
    assert_eq!(model.list.ready().map(|prs| prs.len()), Some(1));
    // A refresh keeps the old rows on screen instead of flashing "Loading".
    model.begin_list();
    assert!(model.list.ready().is_some());
}

#[test]
fn detail_reply_for_an_old_selection_is_ignored() {
    let mut model = PrViewModel::default();
    let old = model.select(1);
    let new = model.select(2);
    assert!(!model.apply_detail(old, Ok((detail(1), None))));
    assert!(model.apply_detail(
        new,
        Ok((detail(2), Some(String::from("diff --git a/x b/x\n"))))
    ));
    assert_eq!(model.selected_summary().map(|s| s.number), Some(2));
    assert!(model.file_patch("x").is_some());
    model.deselect();
    assert_eq!(model.detail, Loadable::Idle);
    assert_eq!(model.diff, None);
}

#[test]
fn only_one_action_at_a_time() {
    let mut model = PrViewModel::default();
    assert!(model.begin_action("Merging…"));
    assert!(!model.begin_action("Approving…"));
    model.finish_action(Err(String::from("boom")));
    assert_eq!(model.busy, None);
    assert!(
        model
            .notice
            .as_ref()
            .is_some_and(|n| !n.ok && n.text == "boom")
    );
    assert!(model.begin_action("Approving…"));
    model.finish_merge(Err(String::from("not mergeable")));
    assert!(model.notice.as_ref().is_some_and(|n| n.failed_merge));
    model.finish_action(Err(String::from("no")));
    assert!(model.notice.as_ref().is_some_and(|n| !n.failed_merge));
}

#[test]
fn badges_reflect_draft_checks_and_review() {
    let mut row = pr(3);
    assert_eq!(summary_badges(&row), Vec::new());
    row.is_draft = true;
    row.checks = CheckState::Failing;
    row.review = ReviewState::Approved;
    assert_eq!(
        summary_badges(&row),
        [
            ("Draft", Tone::Neutral),
            ("Checks failed", Tone::Danger),
            ("Approved", Tone::Success)
        ]
    );
    assert_eq!(short_date("2026-12-05T10:00:00Z"), "2026-12-05");
    assert_eq!(short_date("x"), "x");
}
