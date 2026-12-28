use std::path::Path;

use creso_github::{
    CheckState, MergeMethod, PullRequestDetail, PullRequestState, PullRequestSummary, ReviewState,
};

use super::{ActionKind, Loadable, PrKey, PrViewModel, Tone, short_date, summary_badges};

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
        inline_comments_error: None,
        files: Vec::new(),
        mergeable: String::new(),
    }
}

#[test]
fn stale_list_replies_are_dropped() {
    let mut model = PrViewModel::new("/repo-a");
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
    let mut model = PrViewModel::new("/repo-a");
    let old = model.select(1);
    let new = model.select(2);
    assert!(!model.apply_detail(old, Ok((detail(1), Ok(String::new())))));
    assert!(model.apply_detail(
        new,
        Ok((detail(2), Ok(String::from("diff --git a/x b/x\n"))))
    ));
    assert_eq!(model.selected_summary().map(|s| s.number), Some(2));
    assert!(model.file_patch("x").is_some());
    model.deselect();
    assert_eq!(model.detail, Loadable::Idle);
    assert_eq!(model.diff, Loadable::Idle);
}

#[test]
fn a_detail_without_its_diff_keeps_the_reason() {
    let mut model = PrViewModel::new("/repo-a");
    let generation = model.select(1);
    let reason = String::from("gh pr diff failed: diff exceeded the maximum");
    assert!(model.apply_detail(generation, Ok((detail(1), Err(reason.clone())))));
    assert!(model.detail.ready().is_some());
    assert_eq!(model.diff, Loadable::Failed(reason));
    assert!(model.file_patch("x").is_none());
}

#[test]
fn only_one_action_at_a_time_per_pr() -> Result<(), &'static str> {
    let mut model = PrViewModel::new("/repo-a");
    model.select(1);
    let first = model
        .begin_action("Merging…", ActionKind::Merge, None)
        .ok_or("expected action token")?;
    assert!(
        model
            .begin_action("Approving…", ActionKind::DraftSubmit, Some(String::new()))
            .is_none()
    );
    let done = model.finish_action(&first, Err(String::from("not mergeable")));
    assert!(done.applied);
    assert!(done.view_changed);
    assert_eq!(model.selected_busy(), None);
    assert!(
        model
            .selected_notice()
            .is_some_and(|n| !n.ok && n.text == "not mergeable" && n.failed_merge)
    );

    let second = model
        .begin_action("Approving…", ActionKind::DraftSubmit, Some(String::new()))
        .ok_or("expected second token")?;
    let done = model.finish_action(&second, Err(String::from("no")));
    assert!(done.applied);
    assert!(
        model
            .selected_notice()
            .is_some_and(|n| !n.ok && !n.failed_merge)
    );
    Ok(())
}

#[test]
fn drafts_stay_isolated_by_project_and_pr() {
    let mut model = PrViewModel::new("/repo-a");
    model.select(1);
    model.set_selected_draft("draft for repo-a #1");

    // Navigate back and open PR #2: draft must not carry over.
    model.deselect();
    model.select(2);
    assert_eq!(model.selected_draft(), "");
    model.set_selected_draft("draft for repo-a #2");

    // Return to PR #1: its draft is restored.
    model.select(1);
    assert_eq!(model.selected_draft(), "draft for repo-a #1");

    // Switch project and open PR #1 in repo-b: completely isolated from repo-a #1.
    assert!(model.set_project(Path::new("/repo-b")));
    model.select(1);
    assert_eq!(model.selected_draft(), "");
    model.set_selected_draft("draft for repo-b #1");

    assert_eq!(
        model.draft(&PrKey::new("/repo-a", 1)),
        "draft for repo-a #1"
    );
    assert_eq!(
        model.draft(&PrKey::new("/repo-a", 2)),
        "draft for repo-a #2"
    );
    assert_eq!(
        model.draft(&PrKey::new("/repo-b", 1)),
        "draft for repo-b #1"
    );
}

#[test]
fn delayed_success_after_navigating_preserves_other_pr_and_clears_unchanged_draft()
-> Result<(), &'static str> {
    let mut model = PrViewModel::new("/repo-a");
    model.select(1);
    model.set_selected_draft("LGTM on #1");
    let token = model
        .begin_action(
            "Posting comment…",
            ActionKind::DraftSubmit,
            Some(String::from("LGTM on #1")),
        )
        .ok_or("expected token")?;

    // Navigate to PR #2 while PR #1's comment is in flight.
    model.deselect();
    model.select(2);
    assert_eq!(model.selected_busy(), None);
    model.set_selected_draft("Needs changes on #2");

    // PR #1's submission succeeds late.
    let completion = model.finish_action(&token, Ok(String::from("Commented on #1.")));
    assert!(completion.applied);
    assert!(!completion.clear_editor);
    assert!(!completion.view_changed);
    assert_eq!(model.selected_draft(), "Needs changes on #2");
    assert_eq!(model.selected_notice(), None);

    // Returning to PR #1 shows its unchanged submitted draft was cleared.
    model.select(1);
    assert_eq!(model.selected_draft(), "");
    assert_eq!(model.selected_busy(), None);
    Ok(())
}

#[test]
fn delayed_success_does_not_clear_newer_edits() -> Result<(), &'static str> {
    let mut model = PrViewModel::new("/repo-a");
    model.select(1);
    model.set_selected_draft("initial comment");
    let token = model
        .begin_action(
            "Posting comment…",
            ActionKind::DraftSubmit,
            Some(String::from("initial comment")),
        )
        .ok_or("expected token")?;

    // User keeps typing a follow-up while the first submission is in flight.
    model.set_selected_draft("initial comment + follow-up");

    let completion = model.finish_action(&token, Ok(String::from("Commented on #1.")));
    assert!(completion.applied);
    assert!(!completion.clear_editor);
    assert!(completion.view_changed);
    assert_eq!(model.selected_draft(), "initial comment + follow-up");

    // Failed submissions also keep the draft intact for retry.
    let retry = model
        .begin_action(
            "Posting comment…",
            ActionKind::DraftSubmit,
            Some(String::from("initial comment + follow-up")),
        )
        .ok_or("expected retry token")?;
    let failed = model.finish_action(&retry, Err(String::from("network error")));
    assert!(!failed.clear_editor);
    assert_eq!(model.selected_draft(), "initial comment + follow-up");
    Ok(())
}

#[test]
fn delayed_failed_merge_never_offers_fix_and_merge_on_another_pr() -> Result<(), &'static str> {
    let mut model = PrViewModel::new("/repo-a");
    model.select(1);
    let token = model
        .begin_action("Merging…", ActionKind::Merge, None)
        .ok_or("expected merge token")?;

    // User switches to PR #2 before PR #1's merge fails.
    model.deselect();
    model.select(2);

    let completion = model.finish_action(&token, Err(String::from("merge conflict on #1")));
    assert!(completion.applied);
    assert!(!completion.view_changed);
    assert_eq!(model.selected_notice(), None);
    assert_eq!(model.selected_busy(), None);

    // Late background notices (review/fix turn end) for PR #1 also cannot leak onto PR #2.
    let pr2_action = model
        .begin_action("Approving…", ActionKind::DraftSubmit, Some(String::new()))
        .ok_or("expected pr2 token")?;
    assert!(!model.set_notice_for(
        &PrKey::new("/repo-a", 1),
        Ok(String::from("The agent merged #1.")),
    ));
    assert_eq!(model.selected_notice(), None);
    assert_eq!(model.selected_busy(), Some("Approving…"));
    let _ = model.finish_action(&pr2_action, Ok(String::from("Approved #2.")));
    Ok(())
}

#[test]
fn project_switch_invalidates_state_and_drops_stale_project_replies() {
    let mut model = PrViewModel::new("/repo-a");
    let refresh_a = model.begin_refresh();
    let list_a = model.begin_list();
    assert!(model.apply_refresh(refresh_a, Some(MergeMethod::Rebase)));
    assert!(model.apply_list(list_a, Ok(vec![pr(10)])));
    let detail_a = model.select(10);
    assert!(model.apply_detail(detail_a, Ok((detail(10), Ok(String::from("diff"))))));
    assert!(!model.needs_refresh());

    // Start in-flight refresh/list/detail for repo-a just before switching to repo-b.
    let stale_refresh = model.begin_refresh();
    let stale_list = model.begin_list();
    let stale_detail = model.select(10);

    // Switch project to repo-b.
    assert!(model.set_project(Path::new("/repo-b")));
    assert_eq!(model.project(), Path::new("/repo-b"));
    assert!(model.needs_refresh());
    assert_eq!(model.list, Loadable::Idle);
    assert_eq!(model.selected, None);
    assert_eq!(model.detail, Loadable::Idle);
    assert_eq!(model.diff, Loadable::Idle);
    assert_eq!(model.selected_notice(), None);
    assert_eq!(model.merge_method, MergeMethod::default());

    // Stale replies from repo-a are ignored and never populate repo-b.
    assert!(!model.apply_refresh(stale_refresh, Some(MergeMethod::Merge)));
    assert_eq!(model.merge_method, MergeMethod::default());
    assert!(!model.apply_list(stale_list, Ok(vec![pr(10)])));
    assert_eq!(model.list, Loadable::Idle);
    assert!(!model.apply_detail(stale_detail, Ok((detail(10), Ok(String::new())))));
    assert_eq!(model.detail, Loadable::Idle);

    // Switching to the same project again is a no-op.
    let list_b = model.begin_list();
    assert!(model.apply_list(list_b, Ok(vec![pr(42)])));
    assert!(!model.set_project(Path::new("/repo-b")));
    assert_eq!(model.list.ready().map(|prs| prs.len()), Some(1));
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
