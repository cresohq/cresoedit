//! Tests for diff encoding, truncation, and hunk staging.

use std::error::Error;
use std::fs;
use std::process::Command;

use tempfile::tempdir;

use super::truncate_commit_diff;
use crate::client::test_support::{commit, lossy};
use crate::{GitRepo, HunkApplyMode};

#[test]
fn truncates_multibyte_diff_at_the_last_boundary_within_the_limit() -> Result<(), &'static str> {
    let diff = "+Grüße aus München 📝\n".repeat(16);
    for limit in 256..300 {
        let mut truncated = diff.clone();
        truncate_commit_diff(&mut truncated, limit);
        let prefix = truncated
            .strip_suffix("\n…(truncated)…\n")
            .ok_or("expected truncation marker")?;
        assert!(diff.starts_with(prefix));
        assert!(prefix.len() <= limit);
        let next = diff
            .get(prefix.len()..)
            .and_then(|rest| rest.chars().next())
            .ok_or("expected more diff text")?;
        assert!(prefix.len() + next.len_utf8() > limit);
    }
    Ok(())
}

fn git(dir: &std::path::Path, args: &[&str]) -> Result<Vec<u8>, Box<dyn Error>> {
    let output = Command::new("git").arg("-C").arg(dir).args(args).output()?;
    if !output.status.success() {
        return Err(format!("git {args:?} failed").into());
    }
    Ok(output.stdout)
}

#[test]
fn apply_hunk_stages_and_discards_partially() -> Result<(), Box<dyn Error>> {
    apply_partial_hunks("\n")
}

#[test]
fn apply_hunk_preserves_crlf_when_staging_unstaging_and_discarding() -> Result<(), Box<dyn Error>> {
    apply_partial_hunks("\r\n")
}

fn apply_partial_hunks(line_ending: &str) -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    git(root, &["init", "-b", "main"])?;
    git(root, &["config", "user.name", "Creso Test"])?;
    git(root, &["config", "user.email", "test@cresoedit.dev"])?;
    git(root, &["config", "core.autocrlf", "false"])?;
    git(root, &["config", "diff.context", "3"])?;
    fs::write(root.join(".gitattributes"), "lines.txt -text diff\n")?;

    let repo = GitRepo::discover(root)?;
    let file = root.join("lines.txt");
    let contents = |first: &str, last: &str| {
        let mut lines = vec![first.to_owned()];
        lines.extend((2..20).map(|line| format!("line{line}")));
        lines.extend([last.to_owned(), String::new()]);
        lines.join(line_ending)
    };
    let baseline = contents("line1", "line20");
    fs::write(&file, &baseline)?;
    repo.stage_file("lines.txt")?;
    commit(&repo, "baseline for hunks")?;

    let edited = contents("CHANGED-A", "CHANGED-B");
    let first_change = contents("CHANGED-A", "line20");
    fs::write(&file, &edited)?;
    let patch = repo.diff_file_with("lines.txt", false, false, lossy)?;
    let hunks = GitRepo::parse_diff_hunks(&patch);
    assert_eq!(hunks.len(), 2, "{patch}");
    let first = hunks.first().ok_or("expected first hunk")?;
    assert!(first.body.contains(&format!("+CHANGED-A{line_ending}")));

    repo.apply_hunk_encoded("lines.txt", first, HunkApplyMode::Stage, |body| {
        Ok(body.as_bytes().to_vec())
    })?;
    assert_eq!(git(root, &["show", ":lines.txt"])?, first_change.as_bytes());
    assert_eq!(fs::read(&file)?, edited.as_bytes());

    let staged_patch = repo.diff_file_with("lines.txt", true, false, lossy)?;
    let staged_hunks = GitRepo::parse_diff_hunks(&staged_patch);
    assert_eq!(staged_hunks.len(), 1, "{staged_patch}");
    let staged = staged_hunks.first().ok_or("expected staged hunk")?;
    repo.apply_hunk_encoded("lines.txt", staged, HunkApplyMode::Unstage, |body| {
        Ok(body.as_bytes().to_vec())
    })?;
    assert_eq!(git(root, &["show", ":lines.txt"])?, baseline.as_bytes());
    assert_eq!(fs::read(&file)?, edited.as_bytes());

    let second = hunks.get(1).ok_or("expected second hunk")?;
    repo.apply_hunk_encoded("lines.txt", second, HunkApplyMode::Discard, |body| {
        Ok(body.as_bytes().to_vec())
    })?;
    assert_eq!(git(root, &["show", ":lines.txt"])?, baseline.as_bytes());
    assert_eq!(fs::read(&file)?, first_change.as_bytes());
    Ok(())
}

fn latin1_decode(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| char::from(byte)).collect()
}

fn latin1_encode(text: &str) -> std::io::Result<Vec<u8>> {
    text.chars()
        .map(|ch| u8::try_from(ch).map_err(std::io::Error::other))
        .collect()
}

#[test]
fn latin1_hunks_show_their_characters_and_stage_their_bytes() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    git(root, &["init", "-b", "main"])?;
    git(root, &["config", "user.name", "Creso Test"])?;
    git(root, &["config", "user.email", "test@cresoedit.dev"])?;
    let repo = GitRepo::discover(root)?;
    let file = root.join("menu.txt");
    let mut baseline = b"caf\xE9\n".to_vec();
    for line in 2..=20 {
        baseline.extend(format!("line{line}\n").into_bytes());
    }
    fs::write(&file, &baseline)?;
    repo.stage_file("menu.txt")?;
    commit(&repo, "baseline")?;

    let mut edited = baseline.clone();
    edited.splice(..4, b"cr\xE8me".iter().copied());
    edited.extend(b"na\xEFve\n");
    fs::write(&file, &edited)?;

    assert_eq!(repo.head_file_bytes("menu.txt")?, Some(baseline));
    let patch = repo.diff_file_with("menu.txt", false, false, latin1_decode)?;
    assert!(patch.contains("+crème"), "{patch}");
    assert!(patch.contains("-café"), "{patch}");
    let hunks = GitRepo::parse_diff_hunks(&patch);
    let first = hunks.first().ok_or("expected a hunk")?;
    repo.apply_hunk_encoded("menu.txt", first, HunkApplyMode::Stage, latin1_encode)?;
    let staged = git(root, &["diff", "--cached", "--no-color"])?;
    assert!(staged.windows(7).any(|w| w == b"+cr\xE8me\n"));
    assert!(!staged.windows(6).any(|w| w == b"na\xEFve"));

    let untracked = root.join("new.txt");
    fs::write(&untracked, b"\xE9t\xE9\n")?;
    let patch = repo.diff_file_with("new.txt", false, true, latin1_decode)?;
    assert!(patch.contains("+été"), "{patch}");
    Ok(())
}

/// Repo with one committed, then modified `x.txt`, an external diff tool, and a textconv driver
/// that would both replace Git's unified diff if they were honoured.
#[cfg(unix)]
fn repo_with_external_diff_tools() -> Result<tempfile::TempDir, Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempdir()?;
    let root = temp.path();
    git(root, &["init", "-b", "main"])?;
    git(root, &["config", "user.name", "Creso Test"])?;
    git(root, &["config", "user.email", "test@cresoedit.dev"])?;
    let tool = root.join(".git").join("external-diff.sh");
    fs::write(&tool, "#!/bin/sh\necho \"EXTERNAL-DIFF-OUTPUT $1\"\n")?;
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755))?;
    let tool = tool.to_str().ok_or("temp path is not UTF-8")?;
    git(root, &["config", "diff.external", tool])?;
    git(root, &["config", "diff.upper.textconv", "tr a-z A-Z <"])?;
    fs::write(root.join(".gitattributes"), "x.txt diff=upper\n")?;
    fs::write(root.join("x.txt"), "one\ntwo\nthree\n")?;
    git(root, &["add", "."])?;
    git(root, &["commit", "-m", "base"])?;
    fs::write(root.join("x.txt"), "one\nchanged\nthree\n")?;
    Ok(temp)
}

#[cfg(unix)]
#[test]
fn diff_file_ignores_external_diff_and_textconv() -> Result<(), Box<dyn Error>> {
    let temp = repo_with_external_diff_tools()?;
    let root = temp.path();
    // Sanity check: plain `git diff` really runs the external tool in this repo.
    let plain = String::from_utf8(git(root, &["diff"])?)?;
    assert!(plain.contains("EXTERNAL-DIFF-OUTPUT"), "{plain}");

    let repo = GitRepo::discover(root)?;
    let patch = repo.diff_file_with("x.txt", false, false, lossy)?;
    assert!(!patch.contains("EXTERNAL-DIFF-OUTPUT"), "{patch}");
    assert!(patch.contains("-two\n+changed\n"), "{patch}");
    let hunks = GitRepo::parse_diff_hunks(&patch);
    let hunk = hunks.first().ok_or("expected a parsed hunk")?;
    assert_eq!(hunks.len(), 1);

    repo.apply_hunk_encoded("x.txt", hunk, HunkApplyMode::Stage, |body| {
        Ok(body.as_bytes().to_vec())
    })?;
    assert_eq!(git(root, &["show", ":x.txt"])?, b"one\nchanged\nthree\n");
    let staged = repo.diff_file_with("x.txt", true, false, lossy)?;
    assert!(staged.contains("-two\n+changed\n"), "{staged}");
    assert_eq!(GitRepo::parse_diff_hunks(&staged).len(), 1);
    Ok(())
}

#[cfg(unix)]
#[test]
fn commit_message_and_commit_diffs_ignore_external_diff() -> Result<(), Box<dyn Error>> {
    let temp = repo_with_external_diff_tools()?;
    let root = temp.path();
    let repo = GitRepo::discover(root)?;

    let unstaged = repo.commit_message_diff(4096)?;
    assert!(!unstaged.contains("EXTERNAL-DIFF-OUTPUT"), "{unstaged}");
    // The commit-message diff keeps textconv (readable summaries), so compare case-insensitively.
    assert!(unstaged.to_lowercase().contains("+changed"), "{unstaged}");

    git(root, &["add", "x.txt"])?;
    let staged = repo.commit_message_diff(4096)?;
    assert!(!staged.contains("EXTERNAL-DIFF-OUTPUT"), "{staged}");
    assert!(staged.to_lowercase().contains("+changed"), "{staged}");

    git(root, &["commit", "-m", "change"])?;
    let shown = repo.commit_show("HEAD")?;
    assert!(!shown.contains("EXTERNAL-DIFF-OUTPUT"), "{shown}");
    assert!(shown.to_lowercase().contains("+changed"), "{shown}");
    Ok(())
}

#[cfg(unix)]
#[test]
fn apply_hunk_handles_tab_in_filename_without_touching_prefix_file() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    git(root, &["init", "-b", "main"])?;
    git(root, &["config", "user.name", "Creso Test"])?;
    git(root, &["config", "user.email", "test@cresoedit.dev"])?;
    git(root, &["config", "diff.context", "3"])?;

    let repo = GitRepo::discover(root)?;
    let tab_name = "tab\there.txt";
    let prefix_name = "tab";
    let tab_file = root.join(tab_name);
    let prefix_file = root.join(prefix_name);

    let contents = |first: &str, last: &str| {
        let mut lines = vec![first.to_owned()];
        lines.extend((2..20).map(|line| format!("line{line}")));
        lines.extend([last.to_owned(), String::new()]);
        lines.join("\n")
    };
    let baseline = contents("line1", "line20");
    let prefix_baseline = "prefix original\n";
    let prefix_edited = "prefix modified\n";

    fs::write(&tab_file, &baseline)?;
    fs::write(&prefix_file, prefix_baseline)?;
    repo.stage_file(tab_name)?;
    repo.stage_file(prefix_name)?;
    commit(&repo, "baseline with tab filename")?;

    let edited = contents("CHANGED-A", "CHANGED-B");
    let first_change = contents("CHANGED-A", "line20");
    fs::write(&tab_file, &edited)?;
    fs::write(&prefix_file, prefix_edited)?;

    let patch = repo.diff_file_with(tab_name, false, false, lossy)?;
    let hunks = GitRepo::parse_diff_hunks(&patch);
    assert_eq!(hunks.len(), 2, "{patch}");
    let first = hunks.first().ok_or("expected first hunk")?;

    // Stage first hunk of "tab\there.txt".
    repo.apply_hunk_encoded(tab_name, first, HunkApplyMode::Stage, |body| {
        Ok(body.as_bytes().to_vec())
    })?;
    assert_eq!(
        git(root, &["show", &format!(":{tab_name}")])?,
        first_change.as_bytes()
    );
    assert_eq!(git(root, &["show", ":tab"])?, prefix_baseline.as_bytes());
    assert_eq!(fs::read(&prefix_file)?, prefix_edited.as_bytes());

    // Unstage that hunk.
    let staged_patch = repo.diff_file_with(tab_name, true, false, lossy)?;
    let staged_hunks = GitRepo::parse_diff_hunks(&staged_patch);
    assert_eq!(staged_hunks.len(), 1, "{staged_patch}");
    let staged = staged_hunks.first().ok_or("expected staged hunk")?;
    repo.apply_hunk_encoded(tab_name, staged, HunkApplyMode::Unstage, |body| {
        Ok(body.as_bytes().to_vec())
    })?;
    assert_eq!(
        git(root, &["show", &format!(":{tab_name}")])?,
        baseline.as_bytes()
    );
    assert_eq!(git(root, &["show", ":tab"])?, prefix_baseline.as_bytes());

    // Discard second hunk of "tab\there.txt".
    let second = hunks.get(1).ok_or("expected second hunk")?;
    repo.apply_hunk_encoded(tab_name, second, HunkApplyMode::Discard, |body| {
        Ok(body.as_bytes().to_vec())
    })?;
    assert_eq!(fs::read(&tab_file)?, first_change.as_bytes());
    assert_eq!(fs::read(&prefix_file)?, prefix_edited.as_bytes());
    assert_eq!(git(root, &["show", ":tab"])?, prefix_baseline.as_bytes());
    Ok(())
}

fn batch_repo() -> Result<(tempfile::TempDir, GitRepo), Box<dyn Error>> {
    let temp = tempdir()?;
    git(temp.path(), &["init", "-b", "main"])?;
    git(temp.path(), &["config", "user.name", "Creso Test"])?;
    git(temp.path(), &["config", "user.email", "test@cresoedit.dev"])?;
    git(temp.path(), &["config", "commit.gpgsign", "false"])?;
    let repo = GitRepo::discover(temp.path())?;
    Ok((temp, repo))
}

fn staged_names(repo: &GitRepo) -> Result<Vec<String>, Box<dyn Error>> {
    let out = git(repo.root(), &["diff", "--cached", "--name-only", "-z"])?;
    let mut names: Vec<String> = lossy(&out)
        .split('\0')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    names.sort();
    Ok(names)
}

#[test]
fn pathspec_chunks_split_on_count_and_bytes() {
    use super::pathspec_chunks;
    let paths = ["a", "b", "c", "d", "e"];
    let by_count = pathspec_chunks(&paths, 2, usize::MAX);
    assert_eq!(by_count.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2, 1]);
    assert_eq!(
        by_count.first().and_then(|c| c.first()).map(String::as_str),
        Some(":(literal)a")
    );
    // Each pathspec is ":(literal)x" (11 bytes) plus one separator byte.
    assert_eq!(
        pathspec_chunks(&paths, 100, 24)
            .iter()
            .map(Vec::len)
            .collect::<Vec<_>>(),
        [2, 2, 1]
    );
    // A single path longer than the byte budget still gets its own chunk.
    assert_eq!(pathspec_chunks(&paths, 100, 1).len(), 5);
    assert_eq!(pathspec_chunks(&paths, 5, usize::MAX).len(), 1);
    assert_eq!(pathspec_chunks::<&str>(&[], 2, 10).len(), 0);
}

#[test]
fn stage_and_unstage_files_batch_literal_paths() -> Result<(), Box<dyn Error>> {
    let (_temp, repo) = batch_repo()?;
    fs::write(repo.root().join("base.txt"), "base\n")?;
    repo.stage_file("base.txt")?;
    commit(&repo, "base")?;

    let names = [
        "plain.txt",
        "with space.txt",
        #[cfg(not(windows))]
        "star*.txt",
        #[cfg(not(windows))]
        "q?.txt",
        "[set].txt",
        #[cfg(not(windows))]
        ":colon.txt",
    ];
    for name in names {
        fs::write(repo.root().join(name), name)?;
    }
    // A decoy that a glob pathspec would match but a literal one must not.
    fs::write(repo.root().join("s.txt"), "decoy")?;

    repo.stage_files(&names)?;
    let mut expected: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
    expected.sort();
    assert_eq!(staged_names(&repo)?, expected);

    repo.unstage_files(&["[set].txt", "with space.txt"])?;
    let mut remaining: Vec<String> = names
        .iter()
        .filter(|n| !matches!(**n, "[set].txt" | "with space.txt"))
        .map(|n| (*n).to_owned())
        .collect();
    remaining.sort();
    assert_eq!(staged_names(&repo)?, remaining);

    repo.unstage_files(&remaining)?;
    assert_eq!(staged_names(&repo)?.len(), 0);
    assert!(repo.stage_files::<&str>(&[]).is_ok());
    assert!(repo.unstage_files::<&str>(&[]).is_ok());
    Ok(())
}

#[test]
fn stage_and_unstage_files_cross_the_chunk_boundary() -> Result<(), Box<dyn Error>> {
    let (_temp, repo) = batch_repo()?;
    fs::write(repo.root().join("base.txt"), "base\n")?;
    repo.stage_file("base.txt")?;
    commit(&repo, "base")?;

    let count = super::MAX_PATHSPECS_PER_CALL + 3;
    let names: Vec<String> = (0..count).map(|i| format!("f{i:04}.txt")).collect();
    for name in &names {
        fs::write(repo.root().join(name), name)?;
    }
    repo.stage_files(&names)?;
    assert_eq!(staged_names(&repo)?.len(), count);

    repo.unstage_files(&names)?;
    assert_eq!(staged_names(&repo)?.len(), 0);
    Ok(())
}

#[test]
fn unstage_files_in_unborn_repo_falls_back_to_rm_cached() -> Result<(), Box<dyn Error>> {
    let (_temp, repo) = batch_repo()?;
    let names = ["one.txt", "two words.txt", "three[1].txt"];
    for name in names {
        fs::write(repo.root().join(name), name)?;
    }
    repo.stage_files(&names)?;
    let listed = lossy(&git(repo.root(), &["ls-files", "--cached"])?);
    assert_eq!(listed.lines().count(), 3);

    repo.unstage_files(&["one.txt", "three[1].txt"])?;
    let listed = lossy(&git(repo.root(), &["ls-files", "--cached"])?);
    assert_eq!(listed.lines().collect::<Vec<_>>(), ["two words.txt"]);
    for name in names {
        assert!(
            repo.root().join(name).is_file(),
            "{name} stays in the worktree"
        );
    }
    Ok(())
}

/// Applies the only hunk of `path` the way the diff view does and returns the status letters of
/// `git status --porcelain` for it.
fn apply_only_hunk(
    repo: &GitRepo,
    path: &str,
    mode: HunkApplyMode,
) -> Result<String, Box<dyn Error>> {
    let staged = mode == HunkApplyMode::Unstage;
    let diff = repo.diff_file_with(path, staged, false, lossy)?;
    let hunks = GitRepo::parse_diff_hunks(&diff);
    let [hunk] = hunks.as_slice() else {
        return Err(format!("expected one hunk, got {}", hunks.len()).into());
    };
    repo.apply_hunk_encoded(path, hunk, mode, |body| Ok(body.as_bytes().to_vec()))?;
    let status = lossy(&git(repo.root(), &["status", "--porcelain", "--", path])?);
    Ok(status.get(..2).unwrap_or_default().to_owned())
}

#[test]
fn the_hunk_of_a_deleted_or_new_file_applies_to_the_file() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    git(root, &["init", "-b", "main"])?;
    let repo = GitRepo::discover(root)?;
    repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    let kept = root.join("kept.txt");
    fs::write(&kept, "one\ntwo\n")?;
    fs::write(root.join("empty.txt"), "")?;
    repo.stage_all()?;
    commit(&repo, "base")?;

    // Deleted: discarding brings the file back, staging stages the deletion.
    fs::remove_file(&kept)?;
    assert_eq!(
        apply_only_hunk(&repo, "kept.txt", HunkApplyMode::Discard)?,
        ""
    );
    assert_eq!(lossy(&fs::read(&kept)?).lines().count(), 2);
    fs::remove_file(&kept)?;
    assert_eq!(
        apply_only_hunk(&repo, "kept.txt", HunkApplyMode::Stage)?,
        "D "
    );
    assert_eq!(
        apply_only_hunk(&repo, "kept.txt", HunkApplyMode::Unstage)?,
        " D"
    );

    // New: unstaging leaves the file untracked, not staged as an empty file.
    fs::write(root.join("new.txt"), "new\n")?;
    repo.stage_file("new.txt")?;
    assert_eq!(
        apply_only_hunk(&repo, "new.txt", HunkApplyMode::Unstage)?,
        "??"
    );

    // Emptied and filled files keep existing.
    fs::write(&kept, "")?;
    assert_eq!(
        apply_only_hunk(&repo, "kept.txt", HunkApplyMode::Stage)?,
        "M "
    );
    fs::write(root.join("empty.txt"), "text\n")?;
    repo.stage_file("empty.txt")?;
    assert_eq!(
        apply_only_hunk(&repo, "empty.txt", HunkApplyMode::Unstage)?,
        " M"
    );
    Ok(())
}

/// A deleted picture has no new side; one that cannot be read is an error, not a deletion.
#[cfg(unix)]
#[test]
fn an_unreadable_picture_is_not_shown_as_deleted() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempdir()?;
    let picture = dir.path().join("a.png");
    fs::write(&picture, b"png")?;
    assert_eq!(
        super::working_tree_bytes(&picture)?.as_deref(),
        Some(b"png".as_slice())
    );
    fs::set_permissions(&picture, fs::Permissions::from_mode(0o000))?;
    if fs::read(&picture).is_err() {
        assert!(super::working_tree_bytes(&picture).is_err());
    }
    fs::remove_file(&picture)?;
    assert_eq!(super::working_tree_bytes(&picture)?, None);
    Ok(())
}
