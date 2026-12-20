use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::Command;

use creso_git::{
    CommitOptions, FileChangeKind, GitError, GitRepo, HunkApplyMode, StashOptions, SyncOptions,
};
use tempfile::{TempDir, tempdir};

fn git(root: &Path, args: &[&str]) -> Result<String, Box<dyn Error>> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()?;
    if !output.status.success() {
        return Err(format!("git {args:?}: {}", String::from_utf8_lossy(&output.stderr)).into());
    }
    Ok(String::from_utf8(output.stdout)?.trim_end().to_owned())
}

fn commit(repo: &GitRepo, message: &str) -> Result<String, GitError> {
    repo.commit_with_options(&CommitOptions {
        message: message.to_owned(),
        ..CommitOptions::default()
    })
}

fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn repository() -> Result<(TempDir, GitRepo), Box<dyn Error>> {
    let dir = tempdir()?;
    git(dir.path(), &["init", "-b", "main"])?;
    git(dir.path(), &["config", "core.autocrlf", "false"])?;
    let repo = GitRepo::discover(dir.path())?;
    repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    git(repo.root(), &["config", "commit.gpgsign", "false"])?;
    Ok((dir, repo))
}

fn commit_file(repo: &GitRepo, text: &str) -> Result<(), Box<dyn Error>> {
    fs::write(repo.root().join("note.txt"), text)?;
    repo.stage_file("note.txt")?;
    commit(repo, text.trim())?;
    Ok(())
}

#[test]
fn checkout_and_merge_refuse_to_replace_local_edits() -> Result<(), Box<dyn Error>> {
    let (_dir, repo) = repository()?;
    commit_file(&repo, "base\n")?;
    repo.create_and_switch_branch_from("incoming", None)?;
    commit_file(&repo, "incoming\n")?;
    repo.switch_branch("main")?;
    let base = git(repo.root(), &["rev-parse", "HEAD"])?;

    fs::write(repo.root().join("note.txt"), "local\n")?;
    assert!(repo.switch_branch("incoming").is_err());
    git(repo.root(), &["config", "merge.autostash", "true"])?;
    assert!(repo.merge_into_branch("incoming", "incoming").is_err());
    assert!(repo.merge_into_branch("incoming", "main").is_err());
    assert_eq!(repo.status()?.branch, "main");
    assert_eq!(git(repo.root(), &["rev-parse", "HEAD"])?, base);
    assert_eq!(fs::read_to_string(repo.root().join("note.txt"))?, "local\n");

    commit_file(&repo, "local\n")?;
    assert!(repo.merge_into_branch("incoming", "main").is_err());
    assert!(repo.status()?.in_merge);
    assert_eq!(repo.status()?.conflicted.len(), 1);
    assert_eq!(git(repo.root(), &["show", ":2:note.txt"])?, "local");
    assert_eq!(git(repo.root(), &["show", ":3:note.txt"])?, "incoming");
    repo.abort_merge()?;
    assert_eq!(fs::read_to_string(repo.root().join("note.txt"))?, "local\n");
    Ok(())
}

#[test]
fn sync_preserves_local_files_and_does_not_push_after_a_failed_merge() -> Result<(), Box<dyn Error>>
{
    let (_dir, repo) = repository()?;
    let root = repo.root();
    commit_file(&repo, "base\n")?;
    let remote = tempdir()?;
    git(remote.path(), &["init", "--bare", "-b", "main"])?;
    let remote_path = remote.path().to_str().ok_or("invalid remote path")?;
    git(root, &["remote", "add", "origin", remote_path])?;
    repo.publish(None)?;
    let clone = tempdir()?;
    let clone_path = clone.path().to_str().ok_or("invalid clone path")?;
    git(root, &["clone", remote_path, clone_path])?;
    let upstream = GitRepo::discover(clone.path())?;
    upstream.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    git(upstream.root(), &["config", "commit.gpgsign", "false"])?;
    fs::write(
        upstream.root().join("settings.local"),
        "upstream settings\n",
    )?;
    upstream.stage_file("settings.local")?;
    commit_file(&upstream, "upstream\n")?;
    upstream.push()?;
    let remote_head = git(remote.path(), &["rev-parse", "HEAD"])?;

    let original_head = git(root, &["rev-parse", "HEAD"])?;
    git(root, &["branch", "different-branch"])?;
    assert!(
        repo.sync_with_options(&SyncOptions::default(), Some("different-branch"))
            .is_err()
    );
    assert_eq!(git(root, &["rev-parse", "HEAD"])?, original_head);

    fs::write(root.join("note.txt"), "local edits\n")?;
    fs::write(root.join("settings.local"), "local settings\n")?;
    assert!(repo.sync().is_err());
    assert_eq!(fs::read_to_string(root.join("note.txt"))?, "local edits\n");
    repo.discard_file("note.txt", false)?;
    assert!(repo.sync().is_err());
    assert_eq!(
        fs::read_to_string(root.join("settings.local"))?,
        "local settings\n"
    );
    assert_eq!(git(remote.path(), &["rev-parse", "HEAD"])?, remote_head);
    assert!(!repo.status()?.in_merge);

    fs::remove_file(root.join("settings.local"))?;
    repo.sync_with_options(&SyncOptions::default(), Some("main"))?;
    assert_eq!(git(root, &["rev-parse", "HEAD"])?, remote_head);
    Ok(())
}

#[test]
fn discard_uses_the_index_and_treats_paths_literally() -> Result<(), Box<dyn Error>> {
    let (_dir, repo) = repository()?;
    let root = repo.root();
    for path in ["one[ab].txt", "onea.txt"] {
        fs::write(root.join(path), "base\n")?;
    }
    repo.stage_all()?;
    commit(&repo, "base")?;
    fs::write(root.join("one[ab].txt"), "staged\n")?;
    fs::write(root.join("onea.txt"), "unrelated edit\n")?;
    repo.stage_file("one[ab].txt")?;
    assert_eq!(repo.status()?.staged.len(), 1);
    fs::write(root.join("one[ab].txt"), "unstaged\n")?;
    repo.discard_file("one[ab].txt", true)?;
    assert_eq!(fs::read_to_string(root.join("one[ab].txt"))?, "unstaged\n");
    repo.discard_file("one[ab].txt", false)?;
    assert_eq!(fs::read_to_string(root.join("one[ab].txt"))?, "staged\n");
    assert_eq!(
        fs::read_to_string(root.join("onea.txt"))?,
        "unrelated edit\n"
    );
    assert_eq!(git(root, &["show", ":one[ab].txt"])?, "staged");
    assert!(repo.discard_file(".", true).is_err());
    assert!(repo.discard_file("../outside.txt", true).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn discarding_a_symlink_removes_only_the_link() -> Result<(), Box<dyn Error>> {
    let (_dir, repo) = repository()?;
    commit_file(&repo, "target\n")?;
    let root = repo.root();
    std::os::unix::fs::symlink("note.txt", root.join("link"))?;
    std::os::unix::fs::symlink("missing.txt", root.join("dangling"))?;
    repo.discard_file("link", true)?;
    repo.discard_file("dangling", true)?;
    assert!(fs::symlink_metadata(root.join("link")).is_err());
    assert!(fs::symlink_metadata(root.join("dangling")).is_err());
    assert_eq!(fs::read_to_string(root.join("note.txt"))?, "target\n");
    Ok(())
}

#[cfg(windows)]
const LITERAL_PATHS: [&str; 3] = ["[id].txt", "a[bc].txt", "[di].txt"];
#[cfg(not(windows))]
const LITERAL_PATHS: [&str; 3] = ["[id].txt", "a*.txt", ":(literal)i.txt"];
const NEIGHBORS: [&str; 3] = ["i.txt", "d.txt", "ab.txt"];
const FILE_COUNT: usize = LITERAL_PATHS.len() + NEIGHBORS.len();

fn write_files(root: &Path, label: &str) -> std::io::Result<()> {
    for path in LITERAL_PATHS.into_iter().chain(NEIGHBORS) {
        fs::write(root.join(path), format!("{label} {path}\n"))?;
    }
    Ok(())
}

#[test]
fn per_file_stage_unstage_and_diff_treat_paths_literally() -> Result<(), Box<dyn Error>> {
    let (_dir, repo) = repository()?;
    let root = repo.root();
    write_files(root, "base")?;
    repo.stage_all()?;
    commit(&repo, "base")?;
    write_files(root, "edited")?;

    assert!(repo.stage_file("").is_err());
    assert_eq!(repo.status()?.staged, []);
    for path in LITERAL_PATHS {
        let relative = format!("./{path}");
        let diff = repo.diff_file_with(&relative, false, false, lossy)?;
        assert_eq!(diff.matches("diff --git ").count(), 1, "{diff}");
        assert!(diff.contains(&format!("+edited {path}\n")), "{diff}");
        repo.stage_file(&relative)?;
        let staged = repo.status()?.staged;
        assert_eq!(staged.len(), 1);
        assert!(staged.iter().any(|entry| entry.path == path));
        repo.unstage_file(&relative)?;
        assert_eq!(repo.status()?.staged, []);
    }

    repo.stage_all()?;
    assert!(repo.unstage_file("").is_err());
    assert_eq!(repo.status()?.staged.len(), FILE_COUNT);
    for path in LITERAL_PATHS {
        let diff = repo.diff_file_with(path, true, false, lossy)?;
        assert_eq!(diff.matches("diff --git ").count(), 1, "{diff}");
        assert!(diff.contains(&format!("+edited {path}\n")), "{diff}");
        repo.unstage_file(path)?;
        let staged = repo.status()?.staged;
        assert_eq!(staged.len(), FILE_COUNT - 1);
        assert!(staged.iter().all(|entry| entry.path != path));
        repo.stage_file(path)?;
    }
    Ok(())
}

#[test]
fn per_file_unstage_in_unborn_repo_treats_paths_literally() -> Result<(), Box<dyn Error>> {
    let (_dir, repo) = repository()?;
    let root = repo.root();
    write_files(root, "new")?;
    repo.stage_all()?;

    for path in LITERAL_PATHS {
        repo.unstage_file(path)?;
        let staged = repo.status()?.staged;
        assert_eq!(staged.len(), FILE_COUNT - 1);
        assert!(staged.iter().all(|entry| entry.path != path));
        assert_eq!(
            fs::read_to_string(root.join(path))?,
            format!("new {path}\n")
        );
        repo.stage_file(path)?;
    }
    Ok(())
}

#[test]
fn conflict_side_checkout_treats_paths_literally() -> Result<(), Box<dyn Error>> {
    let (_dir, repo) = repository()?;
    let root = repo.root();
    write_files(root, "base")?;
    repo.stage_all()?;
    commit(&repo, "base")?;
    repo.create_and_switch_branch_from("incoming", None)?;
    write_files(root, "theirs")?;
    repo.stage_all()?;
    commit(&repo, "incoming changes")?;
    repo.switch_branch("main")?;
    write_files(root, "ours")?;
    repo.stage_all()?;
    commit(&repo, "local changes")?;
    assert!(repo.merge_branch("incoming").is_err());
    assert_eq!(repo.status()?.conflicted.len(), FILE_COUNT);

    let neighbor_contents = NEIGHBORS
        .map(|path| fs::read(root.join(path)))
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let [ours, first, second] = LITERAL_PATHS;
    repo.checkout_ours(ours)?;
    repo.checkout_theirs(first)?;
    repo.checkout_theirs(second)?;
    for (path, side) in [(ours, "ours"), (first, "theirs"), (second, "theirs")] {
        assert_eq!(
            fs::read_to_string(root.join(path))?,
            format!("{side} {path}\n")
        );
    }
    let conflicted = repo.status()?.conflicted;
    assert_eq!(conflicted.len(), NEIGHBORS.len());
    for (path, original) in NEIGHBORS.into_iter().zip(neighbor_contents) {
        assert!(conflicted.iter().any(|entry| entry.path == path));
        assert_eq!(fs::read(root.join(path))?, original);
    }
    Ok(())
}

#[test]
fn stale_hunk_leaves_index_and_worktree_intact() -> Result<(), Box<dyn Error>> {
    let (_dir, repo) = repository()?;
    commit_file(&repo, "base\ncontext\n")?;
    let path = repo.root().join("note.txt");
    fs::write(&path, "first edit\ncontext\n")?;
    let diff = repo.diff_file_with("note.txt", false, false, lossy)?;
    let hunks = GitRepo::parse_diff_hunks(&diff);
    let hunk = hunks.first().ok_or("missing hunk")?;
    fs::write(&path, "new edit\ncontext\n")?;
    assert!(
        repo.apply_hunk_encoded("note.txt", hunk, HunkApplyMode::Discard, |body| Ok(body
            .as_bytes()
            .to_vec()))
            .is_err()
    );
    assert_eq!(fs::read_to_string(&path)?, "new edit\ncontext\n");

    repo.stage_file("note.txt")?;
    assert!(
        repo.apply_hunk_encoded("note.txt", hunk, HunkApplyMode::Stage, |body| Ok(body
            .as_bytes()
            .to_vec()))
            .is_err()
    );
    assert!(
        repo.apply_hunk_encoded("note.txt", hunk, HunkApplyMode::Unstage, |body| Ok(body
            .as_bytes()
            .to_vec()))
            .is_err()
    );
    assert_eq!(
        git(repo.root(), &["show", ":note.txt"])?,
        "new edit\ncontext"
    );
    assert_eq!(fs::read_to_string(&path)?, "new edit\ncontext\n");
    Ok(())
}

#[test]
fn conflicting_stash_pop_keeps_the_stash_available() -> Result<(), Box<dyn Error>> {
    let (_dir, repo) = repository()?;
    commit_file(&repo, "base\n")?;
    fs::write(repo.root().join("note.txt"), "stashed\n")?;
    repo.stash_push_with(&StashOptions {
        message: Some("work in progress".into()),
        ..StashOptions::default()
    })?;
    let before = git(repo.root(), &["rev-parse", "refs/stash"])?;
    commit_file(&repo, "current\n")?;
    assert!(repo.stash_pop().is_err());
    assert_eq!(git(repo.root(), &["rev-parse", "refs/stash"])?, before);
    assert_eq!(repo.stash_list()?.len(), 1);
    assert_eq!(repo.status()?.conflicted.len(), 1);
    assert_eq!(git(repo.root(), &["show", ":2:note.txt"])?, "current");
    assert_eq!(git(repo.root(), &["show", ":3:note.txt"])?, "stashed");
    Ok(())
}

#[test]
fn switch_and_merge_allow_overwriting_gitignored_files_but_protect_untracked()
-> Result<(), Box<dyn Error>> {
    let (_dir, repo) = repository()?;
    let root = repo.root();

    // Base branch (`develop`) tracks a generated manifest file (`mix-manifest.json`).
    fs::write(root.join("mix-manifest.json"), "{\"app.js\":\"v1\"}\n")?;
    repo.stage_file("mix-manifest.json")?;
    commit(&repo, "Track mix-manifest on develop")?;
    git(repo.root(), &["branch", "-m", "main", "develop"])?;

    // Feature branch adds `mix-manifest.json` to `.gitignore` and removes it from Git
    // while keeping/regenerating the ignored build artifact on disk.
    repo.create_and_switch_branch_from("feature/ignore-manifest", None)?;
    fs::write(root.join(".gitignore"), "mix-manifest.json\n")?;
    git(root, &["rm", "--cached", "mix-manifest.json"])?;
    repo.stage_file(".gitignore")?;
    commit(&repo, "Ignore mix-manifest.json")?;
    fs::write(
        root.join("mix-manifest.json"),
        "{\"app.js\":\"local-build\"}\n",
    )?;

    // Switching back to `develop` succeeds just like standard `git switch` / Cursor / VS Code.
    repo.switch_branch("develop")?;
    assert_eq!(repo.status()?.branch, "develop");
    assert_eq!(
        fs::read_to_string(root.join("mix-manifest.json"))?,
        "{\"app.js\":\"v1\"}\n"
    );

    // Creating a branch from `develop` while on `feature/ignore-manifest` with a local
    // ignored manifest also succeeds cleanly.
    repo.switch_branch("feature/ignore-manifest")?;
    fs::write(
        root.join("mix-manifest.json"),
        "{\"app.js\":\"local-build-2\"}\n",
    )?;
    repo.create_and_switch_branch_from("from-develop", Some("develop"))?;
    assert_eq!(repo.status()?.branch, "from-develop");
    assert_eq!(
        fs::read_to_string(root.join("mix-manifest.json"))?,
        "{\"app.js\":\"v1\"}\n"
    );

    // Merging a commit that adds a tracked file whose path is gitignored on the current
    // branch also overwrites the ignored file instead of aborting.
    repo.switch_branch("develop")?;
    fs::write(root.join("mix-manifest.json"), "{\"app.js\":\"v2\"}\n")?;
    repo.stage_file("mix-manifest.json")?;
    commit(&repo, "Update mix-manifest on develop")?;
    repo.switch_branch("feature/ignore-manifest")?;
    fs::write(
        root.join("mix-manifest.json"),
        "{\"app.js\":\"local-build-3\"}\n",
    )?;
    // Non-ignored untracked file that collides with `develop` must still be protected!
    repo.switch_branch("develop")?;
    fs::write(root.join("untracked-collision.txt"), "tracked on develop\n")?;
    repo.stage_file("untracked-collision.txt")?;
    commit(&repo, "Add tracked file on develop")?;

    repo.switch_branch("feature/ignore-manifest")?;
    fs::write(root.join("untracked-collision.txt"), "my unsaved draft\n")?;
    assert!(repo.switch_branch("develop").is_err());
    assert!(repo.merge_branch("develop").is_err());
    assert_eq!(repo.status()?.branch, "feature/ignore-manifest");
    assert_eq!(
        fs::read_to_string(root.join("untracked-collision.txt"))?,
        "my unsaved draft\n"
    );

    // Removing the non-ignored collision allows merging a branch that tracks an ignored file.
    fs::remove_file(root.join("untracked-collision.txt"))?;
    repo.switch_branch("develop")?;
    repo.create_and_switch_branch_from("feature/ignored-merge", None)?;
    fs::write(root.join(".gitignore"), "generated.json\n")?;
    repo.stage_file(".gitignore")?;
    commit(&repo, "Ignore generated.json")?;
    repo.create_and_switch_branch_from("feature/tracks-generated", None)?;
    fs::write(root.join("generated.json"), "{\"from\":\"branch\"}\n")?;
    git(root, &["add", "-f", "generated.json"])?;
    commit(&repo, "Force-track generated.json")?;
    repo.switch_branch("feature/ignored-merge")?;
    fs::write(root.join("generated.json"), "{\"from\":\"local-build\"}\n")?;
    repo.merge_branch("feature/tracks-generated")?;
    assert_eq!(
        fs::read_to_string(root.join("generated.json"))?,
        "{\"from\":\"branch\"}\n"
    );

    Ok(())
}

#[test]
fn unstaging_staged_rename_restores_both_index_paths_and_preserves_worktree()
-> Result<(), Box<dyn Error>> {
    let (_dir, repo) = repository()?;
    let root = repo.root();
    fs::write(root.join("a.txt"), "original content\nline 2\n")?;
    fs::write(root.join("unrelated.txt"), "base\n")?;
    repo.stage_all()?;
    commit(&repo, "initial")?;

    // Pure reproduction from #401: rename with spaces, unstage, expect empty staged diff.
    git(root, &["mv", "a.txt", "b c.txt"])?;
    let summary = repo.status()?;
    let rename = summary
        .staged
        .iter()
        .find(|entry| entry.path == "b c.txt")
        .ok_or("expected staged rename for b c.txt")?;
    assert_eq!(rename.kind, FileChangeKind::Renamed);
    assert_eq!(rename.original_path.as_deref(), Some("a.txt"));

    let restore_paths = summary.unstage_paths_for(&["b c.txt"]);
    assert_eq!(restore_paths, ["b c.txt", "a.txt"]);
    repo.unstage_paths(&restore_paths)?;

    assert_eq!(git(root, &["diff", "--cached", "--name-status"])?, "");
    assert!(!root.join("a.txt").exists());
    assert_eq!(
        fs::read_to_string(root.join("b c.txt"))?,
        "original content\nline 2\n"
    );
    let after = repo.status()?;
    assert_eq!(after.staged, []);
    assert!(
        after
            .unstaged
            .iter()
            .any(|entry| entry.path == "a.txt" && entry.kind == FileChangeKind::Deleted)
    );
    assert!(
        after
            .untracked
            .iter()
            .any(|entry| entry.path == "b c.txt" && entry.kind == FileChangeKind::Untracked)
    );

    // Re-stage the rename, add an unrelated staged edit and a worktree edit on the destination.
    repo.stage_file("a.txt")?;
    repo.stage_file("b c.txt")?;
    fs::write(
        root.join("b c.txt"),
        "original content\nline 2\nlocal edit\n",
    )?;
    fs::write(root.join("unrelated.txt"), "unrelated staged\n")?;
    repo.stage_file("unrelated.txt")?;

    let summary = repo.status()?;
    let restore_paths = summary.unstage_paths_for(&["b c.txt"]);
    assert_eq!(restore_paths, ["b c.txt", "a.txt"]);
    repo.unstage_paths(&restore_paths)?;

    assert_eq!(
        git(root, &["diff", "--cached", "--name-status"])?,
        "M\tunrelated.txt"
    );
    assert_eq!(
        fs::read_to_string(root.join("b c.txt"))?,
        "original content\nline 2\nlocal edit\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("unrelated.txt"))?,
        "unrelated staged\n"
    );
    Ok(())
}

#[test]
fn unstaging_multi_selection_handles_literal_renames_and_keeps_copies_distinct()
-> Result<(), Box<dyn Error>> {
    let (_dir, repo) = repository()?;
    let root = repo.root();
    git(root, &["config", "status.renames", "copies"])?;
    fs::write(root.join("[old].txt"), "alpha\nbeta\ngamma\ndelta\n")?;
    fs::write(root.join("old.txt"), "neighbor must stay intact\n")?;
    fs::write(root.join("src.txt"), "copy1\ncopy2\ncopy3\ncopy4\ncopy5\n")?;
    fs::write(root.join("other.txt"), "other base\n")?;
    fs::write(root.join("keep.txt"), "keep base\n")?;
    repo.stage_all()?;
    commit(&repo, "base")?;

    git(root, &["mv", "[old].txt", "new [ab].txt"])?;
    fs::write(root.join("copy.txt"), "copy1\ncopy2\ncopy3\ncopy4\ncopy5\n")?;
    fs::write(
        root.join("src.txt"),
        "copy1\ncopy2\ncopy3\ncopy4\ncopy5\nsource staged edit\n",
    )?;
    fs::write(root.join("other.txt"), "other staged\n")?;
    fs::write(root.join("keep.txt"), "keep staged\n")?;
    repo.stage_file("copy.txt")?;
    repo.stage_file("src.txt")?;
    repo.stage_file("other.txt")?;
    repo.stage_file("keep.txt")?;

    let summary = repo.status()?;
    assert!(summary.staged.iter().any(|entry| {
        entry.path == "new [ab].txt"
            && entry.kind == FileChangeKind::Renamed
            && entry.original_path.as_deref() == Some("[old].txt")
    }));
    assert!(summary.staged.iter().any(|entry| {
        entry.path == "copy.txt"
            && entry.kind == FileChangeKind::Copied
            && entry.original_path.as_deref() == Some("src.txt")
    }));

    // Multi-select the copy, the rename, and `other.txt`; leave `src.txt` and `keep.txt` staged.
    let restore_paths = summary.unstage_paths_for(&["copy.txt", "new [ab].txt", "other.txt"]);
    assert_eq!(
        restore_paths,
        ["copy.txt", "new [ab].txt", "[old].txt", "other.txt"]
    );
    repo.unstage_paths(&restore_paths)?;

    let cached = git(root, &["diff", "--cached", "--name-status"])?;
    assert_eq!(cached, "M\tkeep.txt\nM\tsrc.txt");
    assert_eq!(
        fs::read_to_string(root.join("old.txt"))?,
        "neighbor must stay intact\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("new [ab].txt"))?,
        "alpha\nbeta\ngamma\ndelta\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("copy.txt"))?,
        "copy1\ncopy2\ncopy3\ncopy4\ncopy5\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("other.txt"))?,
        "other staged\n"
    );
    let after = repo.status()?;
    assert!(
        after
            .unstaged
            .iter()
            .any(|entry| entry.path == "[old].txt" && entry.kind == FileChangeKind::Deleted)
    );
    assert!(
        after
            .untracked
            .iter()
            .any(|entry| entry.path == "new [ab].txt" && entry.kind == FileChangeKind::Untracked)
    );
    assert!(
        after
            .untracked
            .iter()
            .any(|entry| entry.path == "copy.txt" && entry.kind == FileChangeKind::Untracked)
    );
    Ok(())
}

#[test]
fn unstage_paths_handles_unborn_repo_and_does_not_rm_cached_when_head_exists()
-> Result<(), Box<dyn Error>> {
    let (_dir, repo) = repository()?;
    let root = repo.root();
    fs::write(root.join("a.txt"), "first\n")?;
    fs::write(root.join("b[xy].txt"), "second\n")?;
    repo.stage_all()?;

    repo.unstage_paths(&["a.txt", "b[xy].txt"])?;
    assert_eq!(repo.status()?.staged, []);
    assert_eq!(fs::read_to_string(root.join("a.txt"))?, "first\n");
    assert_eq!(fs::read_to_string(root.join("b[xy].txt"))?, "second\n");

    repo.stage_all()?;
    commit(&repo, "initial")?;
    fs::write(root.join("a.txt"), "edited\n")?;
    repo.stage_file("a.txt")?;

    // Failing `git restore --staged` on a repo with HEAD must not fall back to `git rm --cached`.
    assert!(repo.unstage_paths(&["a.txt", "missing.txt"]).is_err());
    assert_eq!(
        git(root, &["diff", "--cached", "--name-status"])?,
        "M\ta.txt"
    );
    Ok(())
}
