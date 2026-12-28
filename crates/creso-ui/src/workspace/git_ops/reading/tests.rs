#![expect(
    clippy::unwrap_used,
    reason = "`creso_kit::test` ignores a returned error, so a test must panic to fail"
)]

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use creso_core::GitProfile;
use creso_git::{BranchInfo, CommitNode, GitIdentity, GitRepo, RefsOverview, StashEntry};
use creso_kit::component::input::TextareaState;
use creso_kit::{AppContext as _, Context, Entity, IntoElement, Render, TestAppContext, Window};

use super::{GitReading, apply_bound_profile};
use crate::workspace::state::GitWorkspaceState;

fn git(dir: &Path, args: &[&str]) -> Result<(), Box<dyn Error>> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output()?;
    if out.status.success() {
        return Ok(());
    }
    Err(format!("git {args:?}: {}", String::from_utf8_lossy(&out.stderr)).into())
}

/// A repository with one commit by `Old <old@example.com>`, its own identity.
fn repository(dir: &Path) -> Result<GitRepo, Box<dyn Error>> {
    fs::create_dir_all(dir)?;
    git(dir, &["init", "-q", "-b", "main"])?;
    git(dir, &["config", "user.name", "Old"])?;
    git(dir, &["config", "user.email", "old@example.com"])?;
    git(dir, &["config", "commit.gpgsign", "false"])?;
    git(dir, &["commit", "-q", "--allow-empty", "-m", "first"])?;
    Ok(GitRepo::discover(dir)?)
}

/// A repository at `root` with an initialized submodule at each of `paths`.
fn repository_with_submodules(root: &Path, paths: &[&str]) -> Result<GitRepo, Box<dyn Error>> {
    let repo = repository(root)?;
    for path in paths {
        repository(&root.join(path))?;
        let key = format!("submodule.{path}.path");
        git(root, &["config", "--file", ".gitmodules", &key, path])?;
    }
    Ok(repo)
}

/// Makes `git status` fail in the repository at `root`, but not reading its commits.
fn break_index(root: &Path) -> std::io::Result<()> {
    fs::write(root.join(".git/index"), "not an index")
}

fn work_profile(email: &str) -> GitProfile {
    GitProfile {
        id: String::from("work"),
        label: String::from("Work"),
        name: String::from("Worker"),
        email: email.to_owned(),
    }
}

fn bind(repo: &GitRepo, profile: &str) -> BTreeMap<String, String> {
    BTreeMap::from([(
        repo.root().to_string_lossy().into_owned(),
        profile.to_owned(),
    )])
}

fn identity(name: &str, email: &str) -> GitIdentity {
    GitIdentity {
        name: name.to_owned(),
        email: email.to_owned(),
    }
}

#[test]
fn only_the_bound_profile_changes_the_identity_of_a_repository() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let repo = repository(&dir.path().join("bound"))?;
    let other = repository(&dir.path().join("other"))?;
    let profiles = [work_profile("work@example.com")];

    apply_bound_profile(&repo, &profiles, &bind(&other, "work"))?;
    apply_bound_profile(&repo, &profiles, &bind(&repo, "deleted"))?;
    assert_eq!(repo.identity()?, identity("Old", "old@example.com"));

    apply_bound_profile(&repo, &profiles, &bind(&repo, "work"))?;
    assert_eq!(repo.identity()?, identity("Worker", "work@example.com"));
    Ok(())
}

/// Commits would go out under another name, so the caller must be able to say so.
#[test]
fn a_profile_that_cannot_be_set_is_an_error() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let repo = repository(dir.path())?;
    let bindings = bind(&repo, "work");
    assert!(apply_bound_profile(&repo, &[work_profile(" ")], &bindings).is_err());
    assert_eq!(repo.identity()?, identity("Old", "old@example.com"));
    Ok(())
}

#[test]
fn a_readable_repository_has_no_problem() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let repo = repository_with_submodules(dir.path(), &["lib"])?;
    let reading = GitReading::complete(&repo, repo.status(), &[], &BTreeMap::new(), &[]);
    assert_eq!(reading.problem, None);
    assert!(reading.summary.is_some());
    assert_eq!(reading.identity, Some(identity("Old", "old@example.com")));
    assert_eq!(reading.refs.history.len(), 1);
    assert_eq!(reading.submodules.len(), 1);
    Ok(())
}

#[test]
fn a_submodule_without_a_status_is_left_out_and_named() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let repo = repository_with_submodules(dir.path(), &["broken", "lib"])?;
    break_index(&dir.path().join("broken"))?;
    let reading = GitReading::complete(&repo, repo.status(), &[], &BTreeMap::new(), &[]);
    let shown: Vec<_> = reading
        .submodules
        .iter()
        .map(|sub| sub.rel_path.as_str())
        .collect();
    assert_eq!(shown, ["lib"]);
    let problem = reading.problem.ok_or("the problem is not reported")?;
    assert!(problem.starts_with("broken: "), "{problem}");
    Ok(())
}

#[test]
fn a_submodule_whose_profile_cannot_be_set_is_still_shown() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let repo = repository_with_submodules(dir.path(), &["lib"])?;
    let lib = GitRepo::discover(&dir.path().join("lib"))?;
    let reading = GitReading::complete(
        &repo,
        repo.status(),
        &[work_profile("")],
        &bind(&lib, "work"),
        &[],
    );
    assert_eq!(reading.submodules.len(), 1);
    let problem = reading.problem.ok_or("the problem is not reported")?;
    assert!(problem.starts_with("lib: "), "{problem}");
    Ok(())
}

/// The status is what the panel is about, so its error is the one to show.
#[test]
fn an_unreadable_status_comes_before_other_problems() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let repo = repository_with_submodules(dir.path(), &["broken"])?;
    break_index(dir.path())?;
    break_index(&dir.path().join("broken"))?;
    let status = repo.status();
    let reason = status
        .as_ref()
        .err()
        .map(ToString::to_string)
        .ok_or("the status is readable")?;
    let reading = GitReading::complete(&repo, status, &[], &BTreeMap::new(), &[]);
    assert_eq!(reading.problem, Some(reason));
    assert_eq!(reading.summary, None);
    // What Git can still tell is there.
    assert_eq!(reading.refs.history.len(), 1);
    Ok(())
}

struct Field(Entity<TextareaState>);

impl Render for Field {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        creso_kit::div()
    }
}

/// The Git panel of a repository with a branch, a commit, and a stash.
fn shown_state(cx: &mut TestAppContext) -> GitWorkspaceState {
    cx.update(creso_kit::init);
    let input = cx
        .add_window(|window, cx| Field(cx.new(|cx| TextareaState::new(window, cx))))
        .read_with(cx, |field, _| field.0.clone())
        .unwrap();
    let mut shown = GitWorkspaceState::new(input);
    shown.identity = Some(identity("Old", "old@example.com"));
    shown.branches = vec![branch("shown")];
    shown.history = Arc::new(vec![commit("shown")]);
    shown.stashes = Arc::new(vec![StashEntry {
        index: 0,
        oid: String::from("shown"),
        message: String::from("shown"),
    }]);
    shown
}

fn branch(name: &str) -> BranchInfo {
    BranchInfo {
        name: name.to_owned(),
        is_current: true,
        is_remote: false,
        upstream: None,
        upstream_gone: false,
        ahead: 0,
        behind: 0,
        last_commit_subject: String::new(),
    }
}

fn commit(hash: &str) -> CommitNode {
    CommitNode {
        hash: hash.to_owned(),
        short_hash: hash.to_owned(),
        parents: Vec::new(),
        refs: Vec::new(),
        subject: String::new(),
        author: String::new(),
        timestamp: 0,
        graph: String::new(),
    }
}

/// A refresh that found only the commit `new`.
fn reading(problem: Option<&str>, identity: Option<GitIdentity>) -> GitReading {
    GitReading {
        summary: None,
        refs: RefsOverview {
            branches: Vec::new(),
            history: vec![commit("new")],
            stashes: Vec::new(),
            problem: problem.map(str::to_owned),
        },
        identity,
        submodules: Vec::new(),
        problem: None,
    }
}

#[creso_kit::test]
fn lists_that_could_not_be_read_keep_what_is_shown(cx: &mut TestAppContext) {
    let shown = shown_state(cx);
    let mut reading = reading(Some("no access"), None);
    reading.keep_shown(&shown);
    assert_eq!(reading.refs.branches, shown.branches);
    assert_eq!(reading.refs.stashes, *shown.stashes);
    assert_eq!(reading.identity, shown.identity);
    assert_eq!(reading.refs.history, [commit("new")]);
}

/// The last stash was dropped: it must not come back from the panel.
#[creso_kit::test]
fn lists_that_are_really_empty_replace_what_is_shown(cx: &mut TestAppContext) {
    let shown = shown_state(cx);
    let new_identity = identity("New", "new@example.com");
    let mut reading = reading(None, Some(new_identity.clone()));
    reading.keep_shown(&shown);
    assert_eq!(reading.refs.branches, []);
    assert_eq!(reading.refs.stashes, []);
    assert_eq!(reading.identity, Some(new_identity));
}
