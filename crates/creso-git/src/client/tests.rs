use std::error::Error;
use std::fs;
use std::process::Command;

use tempfile::tempdir;

use super::GitRepo;
use crate::compute_gutter_marks;

fn run_setup_git(dir: &std::path::Path, args: &[&str]) -> Result<(), Box<dyn Error>> {
    let status = Command::new("git").arg("-C").arg(dir).args(args).status()?;
    if !status.success() {
        return Err(format!("git {args:?} failed").into());
    }
    Ok(())
}

#[test]
fn full_git_lifecycle_on_temp_repo() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();

    run_setup_git(root, &["init", "-b", "main"])?;
    run_setup_git(root, &["config", "user.name", "Creso Test"])?;
    run_setup_git(root, &["config", "user.email", "test@cresoedit.dev"])?;

    let repo = GitRepo::discover(root)?;
    let file = root.join("app.rs");
    fs::write(&file, "fn main() {\n    println!(\"v1\");\n}\n")?;

    // 1. Untracked file visible + synthetic diff works.
    let status = repo.status()?;
    assert_eq!(status.branch, "main");
    assert_eq!(status.untracked.len(), 1);
    let untracked_diff = repo.diff_file("app.rs", false, true)?;
    assert!(untracked_diff.contains("+fn main()"));

    // 2. Stage & commit.
    repo.stage_file("app.rs")?;
    assert_eq!(repo.status()?.staged.len(), 1);
    repo.commit("initial commit")?;
    assert_eq!(repo.status()?.total_changes(), 0);

    // 3. Modify -> unstaged diff + gutter marks against HEAD.
    fs::write(
        &file,
        "fn main() {\n    println!(\"v2\");\n    let ok = true;\n}\n",
    )?;
    let status = repo.status()?;
    assert_eq!(status.unstaged.len(), 1);
    let diff = repo.diff_file("app.rs", false, false)?;
    assert!(diff.contains("-    println!(\"v1\");"));
    assert!(diff.contains("+    println!(\"v2\");"));

    let head_text = repo
        .head_file_content("app.rs")?
        .ok_or("expected HEAD file")?;
    let current_text = fs::read_to_string(&file)?;
    let marks = compute_gutter_marks(&head_text, &current_text);
    assert_ne!(marks.len(), 0);

    // 4. Discard restores clean tree.
    repo.discard_file("app.rs", false)?;
    assert_eq!(repo.status()?.total_changes(), 0);

    // 5. Create & switch branch.
    repo.create_and_switch_branch("feat/git-ui")?;
    assert_eq!(repo.status()?.branch, "feat/git-ui");
    let branches = repo.branches()?;
    assert!(
        branches
            .iter()
            .any(|b| b.name == "feat/git-ui" && b.is_current)
    );
    assert!(branches.iter().any(|b| b.name == "main" && !b.is_current));

    repo.switch_branch("main")?;
    assert_eq!(repo.status()?.branch, "main");

    // 6. Create branch from an explicit start point.
    repo.create_and_switch_branch_from("from-main", Some("main"))?;
    assert_eq!(repo.status()?.branch, "from-main");

    // 7. Undo last commit restores message and keeps changes staged.
    fs::write(&file, "fn main() {\n    println!(\"undo-me\");\n}\n")?;
    repo.stage_file("app.rs")?;
    repo.commit("commit to undo")?;
    let undone = repo.undo_last_commit(false)?;
    assert_eq!(undone, "commit to undo");
    assert_eq!(repo.status()?.staged.len(), 1);

    // 8. Identity read/write.
    repo.set_local_identity("Local Dev", "local@cresoedit.dev")?;
    let identity = repo.identity()?;
    assert_eq!(identity.name, "Local Dev");
    assert_eq!(identity.email, "local@cresoedit.dev");

    // 9. Graph log returns at least the initial commit.
    let graph = repo.log_graph(20)?;
    assert_ne!(graph.len(), 0);
    assert!(graph.iter().any(|n| !n.short_hash.is_empty()));

    // 10. Amend staged changes into HEAD (no upstream → allowed).
    repo.amend(Some("amended commit"), false)?;
    assert_eq!(repo.status()?.total_changes(), 0);
    assert_eq!(repo.head_commit_message()?, "amended commit");

    // 11. Stash list / apply / drop.
    fs::write(&file, "fn main() {\n    println!(\"stash-me\");\n}\n")?;
    repo.stash_push(Some("wip"))?;
    assert_eq!(repo.status()?.total_changes(), 0);
    let stashes = repo.stash_list()?;
    assert_eq!(stashes.len(), 1);
    repo.stash_apply(0)?;
    assert_ne!(repo.status()?.total_changes(), 0);
    repo.stash_drop(0)?;
    assert_eq!(repo.stash_list()?.len(), 0);
    repo.discard_file("app.rs", false)?;

    // 12. Delete a non-current local branch.
    repo.switch_branch("main")?;
    repo.delete_branch("feat/git-ui", false)?;
    assert!(!repo.branches()?.iter().any(|b| b.name == "feat/git-ui"));

    // 13. Rename branch.
    repo.rename_branch("from-main", "renamed-main")?;
    assert!(repo.branches()?.iter().any(|b| b.name == "renamed-main"));

    Ok(())
}

#[test]
fn commits_stay_local_and_merge_checks_the_destination() -> Result<(), Box<dyn Error>> {
    let local = tempdir()?;
    let remote = tempdir()?;
    let root = local.path();
    run_setup_git(remote.path(), &["init", "--bare", "-b", "main"])?;
    run_setup_git(root, &["init", "-b", "main"])?;
    let repo = GitRepo::discover(root)?;
    repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    let remote_path = remote.path().to_str().ok_or("remote path is not UTF-8")?;
    run_setup_git(root, &["remote", "add", "origin", remote_path])?;
    run_setup_git(root, &["commit", "--allow-empty", "-m", "Base"])?;
    repo.publish(None)?;
    repo.create_and_switch_branch_from("work", Some("refs/heads/main"))?;
    for name in ["first.txt", "second.txt"] {
        fs::write(root.join(name), name)?;
        repo.stage_file(name)?;
        repo.commit(name)?;
    }
    assert_eq!(repo.status()?.upstream, None);
    assert!(repo.merge_into_branch("refs/heads/work", "main").is_err());
    repo.switch_branch("main")?;
    repo.switch_branch("work")?;
    assert_eq!(repo.undo_last_commit(false)?, "second.txt");
    assert_eq!(repo.status()?.staged.len(), 1);
    repo.commit("Restored second local commit")?;
    repo.switch_branch("main")?;
    repo.merge_into_branch("refs/heads/work", "main")?;
    assert_eq!(repo.status()?.branch, "main");
    assert_eq!(repo.status()?.ahead, 2);
    assert_eq!(repo.status()?.total_changes(), 0);
    let remote_heads = Command::new("git")
        .args(["ls-remote", "--heads", remote_path])
        .output()?;
    assert!(remote_heads.status.success());
    let refs = String::from_utf8(remote_heads.stdout)?;
    assert_eq!(refs.lines().count(), 1);
    assert!(refs.ends_with("\trefs/heads/main\n"));
    Ok(())
}

#[test]
fn delete_remote_branch_removes_remote_and_tracking_ref() -> Result<(), Box<dyn Error>> {
    let local = tempdir()?;
    let remote = tempdir()?;
    let root = local.path();
    run_setup_git(remote.path(), &["init", "--bare", "-b", "main"])?;
    run_setup_git(root, &["init", "-b", "main"])?;
    let repo = GitRepo::discover(root)?;
    repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    let remote_path = remote.path().to_str().ok_or("remote path is not UTF-8")?;
    run_setup_git(root, &["remote", "add", "origin", remote_path])?;
    run_setup_git(root, &["commit", "--allow-empty", "-m", "Base"])?;
    repo.publish(None)?;

    repo.create_and_switch_branch("feature/server")?;
    repo.publish(None)?;
    repo.switch_branch("main")?;
    assert!(
        repo.branches()?
            .iter()
            .any(|branch| branch.name == "origin/feature/server")
    );

    repo.delete_remote_branch("origin/feature/server")?;

    assert!(
        !repo
            .branches()?
            .iter()
            .any(|branch| branch.name == "origin/feature/server")
    );
    let remote_heads = Command::new("git")
        .args(["ls-remote", "--heads", remote_path])
        .output()?;
    assert!(remote_heads.status.success());
    let refs = String::from_utf8(remote_heads.stdout)?;
    assert!(!refs.contains("refs/heads/feature/server"));
    assert!(refs.contains("refs/heads/main"));
    assert!(repo.delete_remote_branch("origin").is_err());
    assert!(repo.delete_remote_branch("upstream/gone").is_err());
    Ok(())
}

#[test]
fn confirms_stash_identity_before_drop() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    run_setup_git(root, &["init", "-b", "main"])?;
    let repo = GitRepo::discover(root)?;
    repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    run_setup_git(root, &["commit", "--allow-empty", "-m", "Base"])?;
    fs::write(root.join("one"), "first")?;
    repo.stash_push(Some("First stash"))?;
    let confirmed = repo
        .stash_list()?
        .into_iter()
        .next()
        .ok_or("first stash missing")?;
    fs::write(root.join("two"), "second")?;
    repo.stash_push(Some("Second stash"))?;
    assert!(repo.stash_drop_confirmed(&confirmed).is_err());
    assert_eq!(repo.stash_list()?.len(), 2);
    let newest = repo
        .stash_list()?
        .into_iter()
        .next()
        .ok_or("second stash missing")?;
    repo.stash_drop_confirmed(&newest)?;
    repo.stash_drop_confirmed(&confirmed)?;
    assert_eq!(repo.stash_list()?.len(), 0);
    Ok(())
}

#[test]
fn commit_show_returns_patch_for_head() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    run_setup_git(root, &["init", "-b", "main"])?;
    run_setup_git(root, &["config", "user.name", "Creso Test"])?;
    run_setup_git(root, &["config", "user.email", "test@cresoedit.dev"])?;
    let repo = GitRepo::discover(root)?;
    let file = root.join("note.txt");
    fs::write(&file, "one\n")?;
    repo.stage_file("note.txt")?;
    repo.commit("first")?;
    fs::write(&file, "two\n")?;
    repo.stage_file("note.txt")?;
    repo.commit("second")?;
    let patch = repo.commit_show("HEAD")?;
    assert!(patch.contains("-one") || patch.contains("+two") || patch.contains("two"));
    let summary = repo.commit_summary("HEAD")?;
    assert!(summary.contains("second"));
    Ok(())
}

#[test]
fn branch_switch_keeps_local_edits_and_overwrites_ignored() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    run_setup_git(root, &["init", "-b", "main"])?;
    let repo = GitRepo::discover(root)?;
    repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    let tracked = root.join("tracked.txt");
    let ignored = root.join("local.env");
    fs::write(&tracked, "base")?;
    fs::write(root.join(".gitignore"), "local.env\n")?;
    repo.stage_file("tracked.txt")?;
    repo.stage_file(".gitignore")?;
    repo.commit("Base")?;

    repo.create_and_switch_branch("other")?;
    fs::write(&tracked, "other")?;
    fs::write(&ignored, "tracked on other")?;
    repo.stage_file("tracked.txt")?;
    run_setup_git(root, &["add", "-f", "local.env"])?;
    repo.commit("Other")?;
    repo.switch_branch("main")?;

    fs::write(&tracked, "edited locally")?;
    assert!(repo.switch_branch("other").is_err());
    assert!(
        repo.create_and_switch_branch_from("new", Some("other"))
            .is_err()
    );
    assert_eq!(repo.status()?.branch, "main");
    assert!(!repo.branches()?.iter().any(|branch| branch.name == "new"));
    assert_eq!(fs::read_to_string(&tracked)?, "edited locally");
    repo.stage_file("tracked.txt")?;
    assert!(repo.switch_branch("other").is_err());
    assert_eq!(repo.status()?.staged.len(), 1);
    repo.unstage_file("tracked.txt")?;
    repo.discard_file("tracked.txt", false)?;

    // Ignored files match standard `git switch` (`--overwrite-ignore` default):
    // switching to a branch that tracks the file succeeds while unrelated untracked files stay.
    fs::write(&ignored, "local-only generated file")?;
    fs::write(root.join("unrelated.txt"), "keep me")?;
    repo.switch_branch("other")?;
    assert_eq!(repo.status()?.branch, "other");
    assert_eq!(fs::read_to_string(&ignored)?, "tracked on other");
    assert_eq!(fs::read_to_string(root.join("unrelated.txt"))?, "keep me");
    Ok(())
}

#[test]
fn tracks_divergence_for_inactive_branches_and_can_pull_then_push() -> Result<(), Box<dyn Error>> {
    let remote = tempdir()?;
    let local = tempdir()?;
    let other = tempdir()?;
    let root = local.path();
    let remote_path = remote.path().to_str().ok_or("remote path is not UTF-8")?;
    let other_path = other.path().to_str().ok_or("clone path is not UTF-8")?;

    run_setup_git(remote.path(), &["init", "--bare", "-b", "main"])?;
    run_setup_git(root, &["init", "-b", "main"])?;
    let repo = GitRepo::discover(root)?;
    repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    run_setup_git(root, &["remote", "add", "origin", remote_path])?;
    run_setup_git(root, &["commit", "--allow-empty", "-m", "Base"])?;
    repo.publish(None)?;
    run_setup_git(root, &["clone", remote_path, other_path])?;
    let other_repo = GitRepo::discover(other.path())?;
    other_repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    fs::write(other.path().join("remote.txt"), "remote data")?;
    other_repo.stage_file("remote.txt")?;
    other_repo.commit("Remote change")?;
    other_repo.push()?;

    fs::write(root.join("local.txt"), "local data")?;
    repo.stage_file("local.txt")?;
    repo.commit("Local change")?;
    repo.fetch()?;
    assert!(repo.pull_with(crate::PullMode::FfOnly).is_err());
    assert!(repo.push().is_err());

    repo.create_and_switch_branch("feature/HEAD")?;
    let branches = repo.branches()?;
    assert_eq!(
        branches.first().map(|branch| branch.name.as_str()),
        Some("feature/HEAD")
    );
    let main = branches
        .iter()
        .find(|branch| branch.name == "main")
        .ok_or("missing main")?;
    assert_eq!(main.upstream.as_deref(), Some("origin/main"));
    assert_eq!((main.ahead, main.behind), (1, 1));
    assert!(!branches.iter().any(|branch| branch.name == "origin/HEAD"));

    repo.create_and_switch_branch_from("from-remote", Some("refs/remotes/origin/main"))?;
    assert_eq!(repo.head_commit_message()?, "Remote change");
    assert_eq!(repo.status()?.upstream, None);

    repo.switch_branch("main")?;
    run_setup_git(root, &["config", "pull.rebase", "false"])?;
    run_setup_git(root, &["config", "push.default", "nothing"])?;
    repo.sync()?;
    assert_eq!(fs::read_to_string(root.join("local.txt"))?, "local data");
    assert_eq!(fs::read_to_string(root.join("remote.txt"))?, "remote data");
    assert_eq!(repo.status()?.behind, 0);
    assert_eq!(repo.status()?.ahead, 0);

    other_repo.create_and_switch_branch("feature/server")?;
    other_repo.publish(None)?;
    repo.fetch()?;
    repo.switch_remote_branch("refs/remotes/origin/feature/server")?;
    assert_eq!(repo.status()?.branch, "feature/server");

    repo.switch_branch("main")?;
    other_repo.switch_branch("main")?;
    other_repo.pull()?;
    fs::write(other.path().join("local.txt"), "conflicting remote change")?;
    other_repo.stage_file("local.txt")?;
    other_repo.commit("Conflicting remote change")?;
    other_repo.push()?;
    fs::write(root.join("local.txt"), "conflicting local change")?;
    repo.stage_file("local.txt")?;
    repo.commit("Conflicting local change")?;
    let error = repo
        .sync()
        .err()
        .ok_or("sync should stop at the conflicting pull")?;
    assert_eq!(error.code(), crate::GitErrorCode::Conflict);
    let status = repo.status()?;
    assert!(status.in_merge);
    assert_eq!(status.conflicted.len(), 1);
    other_repo.fetch()?;
    assert_eq!(other_repo.status()?.behind, 0);
    Ok(())
}

#[test]
fn apply_hunk_stages_and_discards_partially() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    run_setup_git(root, &["init", "-b", "main"])?;
    run_setup_git(root, &["config", "user.name", "Creso Test"])?;
    run_setup_git(root, &["config", "user.email", "test@cresoedit.dev"])?;

    let repo = GitRepo::discover(root)?;
    let file = root.join("lines.txt");
    let baseline = "\
line1\nline2\nline3\nline4\nline5\nline6\nline7\nline8\nline9\nline10\n\
line11\nline12\nline13\nline14\nline15\nline16\nline17\nline18\nline19\nline20\n";
    fs::write(&file, baseline)?;
    repo.stage_file("lines.txt")?;
    repo.commit("baseline for hunks")?;

    let edited = "\
CHANGED-A\nline2\nline3\nline4\nline5\nline6\nline7\nline8\nline9\nline10\n\
line11\nline12\nline13\nline14\nline15\nline16\nline17\nline18\nline19\nCHANGED-B\n";
    fs::write(&file, edited)?;
    let unstaged = repo.diff_file("lines.txt", false, false)?;
    let hunks = GitRepo::parse_diff_hunks(&unstaged);
    assert!(
        hunks.len() >= 2,
        "expected ≥2 hunks, got {} in:\n{unstaged}",
        hunks.len()
    );
    let first = hunks.first().ok_or("expected first hunk")?.clone();
    repo.apply_hunk("lines.txt", &first, crate::HunkApplyMode::Stage)?;
    let after_stage = repo.status()?;
    assert_eq!(after_stage.staged.len(), 1);
    assert_eq!(after_stage.unstaged.len(), 1);
    repo.apply_hunk("lines.txt", &first, crate::HunkApplyMode::Unstage)?;
    let second = hunks.get(1).ok_or("expected second hunk")?.clone();
    repo.apply_hunk("lines.txt", &second, crate::HunkApplyMode::Discard)?;
    let after_discard = repo.diff_file("lines.txt", false, false)?;
    assert!(!after_discard.contains("CHANGED-B"));
    assert!(after_discard.contains("CHANGED-A"));
    Ok(())
}

#[test]
fn commit_message_diff_prefers_staged_and_truncates() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    run_setup_git(root, &["init", "-b", "main"])?;
    run_setup_git(root, &["config", "user.name", "Creso Test"])?;
    run_setup_git(root, &["config", "user.email", "test@cresoedit.dev"])?;

    let repo = GitRepo::discover(root)?;
    let file = root.join("app.rs");
    fs::write(&file, "fn main() {}\n")?;
    repo.stage_file("app.rs")?;
    repo.commit("initial")?;

    fs::write(&file, "fn main() { /* unstaged */ }\n")?;
    let bulky = format!("pub fn staged() {{\n{}\n}}\n", "    // line\n".repeat(80));
    fs::write(root.join("staged.rs"), &bulky)?;
    repo.stage_file("staged.rs")?;

    let summary = repo.commit_message_diff(8_000)?;
    assert!(summary.contains("Staged:"), "{summary}");
    assert!(summary.contains("staged.rs"), "{summary}");
    assert!(
        !summary.contains("Unstaged:"),
        "staged changes should win over unstaged: {summary}"
    );

    let truncated = repo.commit_message_diff(300)?;
    assert!(truncated.contains("…(truncated)…"), "{truncated}");
    assert!(truncated.len() < summary.len(), "{truncated}");
    Ok(())
}

#[test]
fn commit_message_diff_falls_back_to_unstaged_and_untracked() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    run_setup_git(root, &["init", "-b", "main"])?;
    run_setup_git(root, &["config", "user.name", "Creso Test"])?;
    run_setup_git(root, &["config", "user.email", "test@cresoedit.dev"])?;

    let repo = GitRepo::discover(root)?;
    let file = root.join("app.rs");
    fs::write(&file, "fn main() {}\n")?;
    repo.stage_file("app.rs")?;
    repo.commit("initial")?;

    fs::write(&file, "fn main() { println!(\"hi\"); }\n")?;
    fs::write(root.join("new.rs"), "pub fn fresh() {}\n")?;

    let summary = repo.commit_message_diff(8_000)?;
    assert!(summary.contains("Unstaged:"), "{summary}");
    assert!(summary.contains("app.rs"), "{summary}");
    assert!(summary.contains("Untracked:"), "{summary}");
    assert!(summary.contains("new.rs"), "{summary}");

    assert!(repo.commit_message_diff(8_000)?.contains("Unstaged:"));
    repo.discard_file("app.rs", false)?;
    fs::remove_file(root.join("new.rs"))?;
    assert_eq!(repo.commit_message_diff(8_000)?.trim(), "");
    Ok(())
}

#[test]
fn checkout_ours_and_theirs_resolves_conflict() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    run_setup_git(root, &["init", "-b", "main"])?;
    run_setup_git(root, &["config", "user.name", "Creso Test"])?;
    run_setup_git(root, &["config", "user.email", "test@cresoedit.dev"])?;

    let repo = GitRepo::discover(root)?;
    let file = root.join("conflict.txt");
    fs::write(&file, "base\n")?;
    repo.stage_file("conflict.txt")?;
    repo.commit("base")?;

    run_setup_git(root, &["switch", "-c", "side-a"])?;
    fs::write(&file, "ours\n")?;
    repo.stage_file("conflict.txt")?;
    repo.commit("ours")?;

    run_setup_git(root, &["switch", "main"])?;
    run_setup_git(root, &["switch", "-c", "side-b"])?;
    fs::write(&file, "theirs\n")?;
    repo.stage_file("conflict.txt")?;
    repo.commit("theirs")?;

    run_setup_git(root, &["switch", "main"])?;
    run_setup_git(root, &["merge", "side-a"])?;
    // Merge side-b into main (has ours from side-a) → conflict.
    let merge = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["merge", "side-b"])
        .output()?;
    assert!(!merge.status.success(), "expected merge conflict");
    assert_ne!(repo.status()?.conflicted.len(), 0);

    repo.checkout_ours("conflict.txt")?;
    assert_eq!(repo.status()?.conflicted.len(), 0);
    assert_eq!(fs::read_to_string(&file)?, "ours\n");

    // Abort and recreate the conflict, then take theirs.
    run_setup_git(root, &["merge", "--abort"])?;
    let merge_again = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["merge", "side-b"])
        .output()?;
    assert!(!merge_again.status.success());
    repo.checkout_theirs("conflict.txt")?;
    assert_eq!(repo.status()?.conflicted.len(), 0);
    assert_eq!(fs::read_to_string(&file)?, "theirs\n");

    Ok(())
}

#[test]
fn sync_auto_publishes_and_handles_rebase_autostash_and_ahead_zero() -> Result<(), Box<dyn Error>> {
    let remote = tempdir()?;
    let local = tempdir()?;
    let other = tempdir()?;
    let remote_path = remote.path().to_str().ok_or("remote path is not UTF-8")?;
    let other_path = other.path().to_str().ok_or("clone path is not UTF-8")?;

    run_setup_git(remote.path(), &["init", "--bare", "-b", "main"])?;
    run_setup_git(local.path(), &["init", "-b", "main"])?;
    let repo = GitRepo::discover(local.path())?;
    repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    run_setup_git(local.path(), &["remote", "add", "origin", remote_path])?;
    fs::write(local.path().join("base.txt"), "base\n")?;
    repo.commit_with_options(&crate::CommitOptions {
        message: String::from("Initial smart commit"),
        all: true,
        ..Default::default()
    })?;

    // 1. Sync on a branch without upstream publishes it automatically (Cursor/VS Code parity).
    assert_eq!(repo.status()?.upstream, None);
    repo.sync()?;
    assert_eq!(repo.status()?.upstream.as_deref(), Some("origin/main"));

    // 2. Clone second copy and push a commit; local has ahead == 0 + dirty working tree.
    run_setup_git(local.path(), &["clone", remote_path, other_path])?;
    let other_repo = GitRepo::discover(other.path())?;
    other_repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    fs::write(other.path().join("remote.txt"), "from remote\n")?;
    other_repo.commit_with_options(&crate::CommitOptions {
        message: String::from("Remote commit"),
        all: true,
        ..Default::default()
    })?;
    other_repo.push()?;

    // Dirty local edit on base.txt: sync with auto_stash + rebase succeeds cleanly.
    fs::write(local.path().join("base.txt"), "local dirty edit\n")?;
    repo.sync_with_options(
        &crate::SyncOptions {
            rebase: Some(true),
            auto_stash: true,
            pull_tags: true,
            follow_tags: false,
            fetch_on_pull: false,
        },
        Some("main"),
    )?;
    assert_eq!(
        fs::read_to_string(local.path().join("remote.txt"))?,
        "from remote\n"
    );
    assert_eq!(
        fs::read_to_string(local.path().join("base.txt"))?,
        "local dirty edit\n"
    );
    assert_eq!(repo.status()?.ahead, 0);
    assert_eq!(repo.status()?.behind, 0);

    // 3. Diverged branch with rebase sync replays local commit linearly and pushes.
    repo.discard_file("base.txt", false)?;
    fs::write(other.path().join("r2.txt"), "r2\n")?;
    other_repo.commit_with_options(&crate::CommitOptions {
        message: String::from("Remote 2"),
        all: true,
        ..Default::default()
    })?;
    other_repo.push()?;

    fs::write(local.path().join("l2.txt"), "l2\n")?;
    repo.commit_with_options(&crate::CommitOptions {
        message: String::from("Local 2"),
        all: true,
        ..Default::default()
    })?;
    repo.sync_with_options(
        &crate::SyncOptions {
            rebase: Some(true),
            auto_stash: false,
            pull_tags: true,
            follow_tags: false,
            fetch_on_pull: true,
        },
        Some("main"),
    )?;
    assert_eq!(repo.status()?.ahead, 0);
    assert_eq!(repo.status()?.behind, 0);
    // Linear history: HEAD has exactly 1 parent (rebased, not a merge commit).
    let head_node = repo.log_graph(1)?;
    assert_eq!(head_node.first().map(|n| n.parents.len()), Some(1));

    Ok(())
}

#[test]
fn fetch_background_updates_upstream_only() -> Result<(), Box<dyn Error>> {
    let remote = tempdir()?;
    let local = tempdir()?;
    let other = tempdir()?;
    let remote_path = remote.path().to_str().ok_or("remote path is not UTF-8")?;
    let other_path = other.path().to_str().ok_or("clone path is not UTF-8")?;

    run_setup_git(remote.path(), &["init", "--bare", "-b", "main"])?;
    run_setup_git(local.path(), &["init", "-b", "main"])?;
    let repo = GitRepo::discover(local.path())?;
    repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    run_setup_git(local.path(), &["remote", "add", "origin", remote_path])?;
    fs::write(local.path().join("base.txt"), "base\n")?;
    repo.commit_with_options(&crate::CommitOptions {
        message: String::from("Initial"),
        all: true,
        ..Default::default()
    })?;
    repo.publish(None)?;

    // No upstream yet on a fresh repo before publish — after publish, background fetch is a no-op
    // success when already up to date.
    repo.fetch_background(std::time::Duration::from_secs(5))?;
    assert_eq!(repo.status()?.behind, 0);

    run_setup_git(local.path(), &["clone", remote_path, other_path])?;
    let other_repo = GitRepo::discover(other.path())?;
    other_repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    fs::write(other.path().join("remote.txt"), "from remote\n")?;
    other_repo.commit_with_options(&crate::CommitOptions {
        message: String::from("Remote commit"),
        all: true,
        ..Default::default()
    })?;
    other_repo.push()?;

    repo.fetch_background(std::time::Duration::from_secs(5))?;
    assert_eq!(repo.status()?.behind, 1);

    // Full background fetch also updates tracking refs (used by the branch picker path).
    fs::write(other.path().join("remote2.txt"), "again\n")?;
    other_repo.commit_with_options(&crate::CommitOptions {
        message: String::from("Remote commit 2"),
        all: true,
        ..Default::default()
    })?;
    other_repo.push()?;
    repo.fetch_all_background(std::time::Duration::from_secs(5))?;
    assert_eq!(repo.status()?.behind, 2);

    // Detached / no-upstream path stays successful (nothing to refresh remotely).
    let orphan = tempdir()?;
    run_setup_git(orphan.path(), &["init", "-b", "main"])?;
    let orphan_repo = GitRepo::discover(orphan.path())?;
    orphan_repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    orphan_repo.fetch_background(std::time::Duration::from_secs(5))?;

    Ok(())
}

#[test]
fn check_if_maybe_rebased_detects_equivalent_commits() -> Result<(), Box<dyn Error>> {
    let remote = tempdir()?;
    let local = tempdir()?;
    let remote_path = remote.path().to_str().ok_or("remote path is not UTF-8")?;

    run_setup_git(remote.path(), &["init", "--bare", "-b", "main"])?;
    run_setup_git(local.path(), &["init", "-b", "main"])?;
    let repo = GitRepo::discover(local.path())?;
    repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    run_setup_git(local.path(), &["remote", "add", "origin", remote_path])?;

    fs::write(local.path().join("a.txt"), "a\n")?;
    repo.commit_with_options(&crate::CommitOptions {
        message: String::from("Base"),
        all: true,
        ..Default::default()
    })?;
    repo.publish(None)?;

    fs::write(local.path().join("b.txt"), "b\n")?;
    repo.commit_with_options(&crate::CommitOptions {
        message: String::from("Feature"),
        all: true,
        ..Default::default()
    })?;
    repo.push()?;

    assert!(!repo.check_if_maybe_rebased("main")?);

    // Amending the pushed commit keeps the same patch with a different OID -> cherry detects `=`.
    repo.amend(Some("Feature reworded"), true)?;
    assert!(repo.check_if_maybe_rebased("main")?);

    Ok(())
}

#[test]
fn image_diff_bytes_covers_untracked_modified_and_deleted() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    run_setup_git(root, &["init", "-b", "main"])?;
    run_setup_git(root, &["config", "user.name", "Creso Test"])?;
    run_setup_git(root, &["config", "user.email", "test@cresoedit.dev"])?;
    let repo = GitRepo::discover(root)?;

    let path = root.join("icon.png");
    let v1 = vec![0x89, 0x50, 0x4E, 0x47, 1, 2, 3];
    let v2 = vec![0x89, 0x50, 0x4E, 0x47, 4, 5, 6];
    fs::write(&path, &v1)?;

    let untracked = repo.image_diff_bytes("icon.png", false, true)?;
    assert_eq!(untracked.old, None);
    assert_eq!(untracked.new.as_deref(), Some(v1.as_slice()));

    repo.stage_file("icon.png")?;
    repo.commit("add icon")?;

    fs::write(&path, &v2)?;
    let unstaged = repo.image_diff_bytes("icon.png", false, false)?;
    assert_eq!(unstaged.old.as_deref(), Some(v1.as_slice()));
    assert_eq!(unstaged.new.as_deref(), Some(v2.as_slice()));

    repo.stage_file("icon.png")?;
    let staged = repo.image_diff_bytes("icon.png", true, false)?;
    assert_eq!(staged.old.as_deref(), Some(v1.as_slice()));
    assert_eq!(staged.new.as_deref(), Some(v2.as_slice()));

    repo.commit("update icon")?;
    fs::remove_file(&path)?;
    let deleted = repo.image_diff_bytes("icon.png", false, false)?;
    assert_eq!(deleted.old.as_deref(), Some(v2.as_slice()));
    assert_eq!(deleted.new, None);

    Ok(())
}

#[test]
fn status_expands_untracked_folders_into_individual_files() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    run_setup_git(root, &["init", "-b", "main"])?;
    let repo = GitRepo::discover(root)?;
    repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;

    fs::create_dir_all(root.join("new_dir/nested"))?;
    fs::write(root.join("new_dir/a.rs"), "pub fn a() {}\n")?;
    fs::write(root.join("new_dir/nested/b.rs"), "pub fn b() {}\n")?;

    let status = repo.status()?;
    let paths: Vec<&str> = status.untracked.iter().map(|e| e.path.as_str()).collect();
    assert!(
        paths.contains(&"new_dir/a.rs"),
        "expected individual file new_dir/a.rs, got {paths:?}"
    );
    assert!(
        paths.contains(&"new_dir/nested/b.rs"),
        "expected individual file new_dir/nested/b.rs, got {paths:?}"
    );
    assert!(
        !paths.contains(&"new_dir/"),
        "must not collapse untracked folder into directory entry: {paths:?}"
    );
    Ok(())
}

#[test]
fn blame_head_file_returns_commit_metadata_and_handles_untracked_files()
-> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    run_setup_git(root, &["init", "-b", "main"])?;
    let repo = GitRepo::discover(root)?;
    repo.set_local_identity("Ada Lovelace", "ada@cresoedit.dev")?;

    let file = root.join("notes.txt");
    fs::write(&file, "line one\nline two\n")?;

    // Before the first commit, HEAD does not exist -> Ok(None).
    assert!(repo.blame_head_file("notes.txt")?.is_none());

    repo.stage_file("notes.txt")?;
    repo.commit("First commit")?;

    repo.set_local_identity("Grace Hopper", "grace@cresoedit.dev")?;
    fs::write(&file, "line one\nline two\nline three\n")?;
    repo.stage_file("notes.txt")?;
    repo.commit("Add third line")?;

    let blame = repo
        .blame_head_file("notes.txt")?
        .ok_or("expected blame for committed file")?;
    assert_eq!(blame.len(), 3);

    let Some(crate::LineBlame::Committed(first)) = blame.line(0) else {
        return Err("expected committed blame on line 0".into());
    };
    assert_eq!(first.author, "Ada Lovelace");
    assert_eq!(first.summary, "First commit");
    assert_eq!(first.short_hash.len(), 7);

    let Some(crate::LineBlame::Committed(third)) = blame.line(2) else {
        return Err("expected committed blame on line 2".into());
    };
    assert_eq!(third.author, "Grace Hopper");
    assert_eq!(third.summary, "Add third line");

    // Remapping against a modified working copy marks edited lines as uncommitted.
    let head_text = repo
        .head_file_content("notes.txt")?
        .ok_or("expected HEAD text")?;
    let remapped = blame.remap_to_text(&head_text, "line one\nline two edited\nline three\n");
    assert_eq!(remapped.line(1), Some(crate::LineBlame::Uncommitted));
    assert_eq!(remapped.line(2), Some(crate::LineBlame::Committed(third)));

    // Untracked files return Ok(None) cleanly.
    fs::write(root.join("untracked.txt"), "draft\n")?;
    assert!(repo.blame_head_file("untracked.txt")?.is_none());

    Ok(())
}
