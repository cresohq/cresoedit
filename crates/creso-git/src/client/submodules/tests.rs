use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::Command;

use super::{GitRepo, parse_gitmodules_paths_z};

fn run_git_cmd(dir: &Path, args: &[&str]) -> Result<(), Box<dyn Error>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .env("GIT_AUTHOR_NAME", "Tester")
        .env("GIT_AUTHOR_EMAIL", "tester@example.com")
        .env("GIT_COMMITTER_NAME", "Tester")
        .env("GIT_COMMITTER_EMAIL", "tester@example.com")
        .args(args)
        .output()?;
    if !out.status.success() {
        return Err(format!(
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        )
        .into());
    }
    Ok(())
}

#[test]
fn parses_gitmodules_null_output() {
    let raw = b"submodule.vendor/lib.path\nvendor/lib\0submodule.ui.path\n./packages/ui/\0";
    let paths = parse_gitmodules_paths_z(raw);
    assert_eq!(paths, vec!["vendor/lib", "packages/ui"]);
}

#[cfg(unix)]
#[test]
fn keeps_backslashes_in_paths() -> Result<(), Box<dyn Error>> {
    // On macOS and Linux a backslash is an ordinary file-name character, not a separator.
    let raw = b"submodule.a\\b.path\na\\b.txt\0";
    assert_eq!(parse_gitmodules_paths_z(raw), vec![r"a\b.txt"]);

    let temp = tempfile::tempdir()?;
    run_git_cmd(temp.path(), &["init", "-q", "-b", "main"])?;
    let file = temp.path().join(r"a\b.txt");
    fs::write(&file, "x\n")?;
    let repo = GitRepo::discover(temp.path())?;
    assert_eq!(repo.relative_path(&file).as_deref(), Some(r"a\b.txt"));
    Ok(())
}

/// Regression (Windows): repo-relative paths kept `\`, so literal pathspecs matched nothing and
/// a chat's changed files in subfolders showed no line counts.
#[cfg(windows)]
#[test]
fn windows_relative_paths_use_git_separators() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    run_git_cmd(temp.path(), &["init", "-q", "-b", "main"])?;
    fs::create_dir_all(temp.path().join("src"))?;
    let file = temp.path().join("src").join("lib.txt");
    fs::write(&file, "one\ntwo\n")?;
    run_git_cmd(temp.path(), &["add", "-A"])?;
    fs::write(&file, "one\nthree\n")?;

    let repo = GitRepo::discover(temp.path())?;
    let rel = repo.relative_path(&file).ok_or("outside the repo")?;
    assert_eq!(rel, "src/lib.txt");
    let stats = repo.path_diff_stats(std::slice::from_ref(&rel))?;
    let stat = stats.get(&rel).ok_or("no stats for the nested file")?;
    assert!(stat.additions > 0, "{stat:?}");
    Ok(())
}

#[test]
fn discovers_initialized_and_ignores_uninitialized_or_ignored_dirty_submodules()
-> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let upstream_sub = temp.path().join("upstream-sub");
    fs::create_dir_all(&upstream_sub)?;
    run_git_cmd(&upstream_sub, &["init", "-b", "main"])?;
    fs::write(upstream_sub.join("lib.rs"), "pub fn v() -> i32 { 1 }\n")?;
    run_git_cmd(&upstream_sub, &["add", "."])?;
    run_git_cmd(&upstream_sub, &["commit", "-m", "init sub"])?;

    let parent = temp.path().join("parent");
    fs::create_dir_all(&parent)?;
    run_git_cmd(&parent, &["init", "-b", "main"])?;
    fs::write(parent.join("README.md"), "# parent\n")?;
    run_git_cmd(&parent, &["add", "."])?;
    run_git_cmd(&parent, &["commit", "-m", "init parent"])?;

    // Add an initialized submodule and mark it `ignore = all` in .gitmodules so parent
    // `git status` hides its changes — direct submodule discovery must still find it.
    run_git_cmd(
        &parent,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            upstream_sub.to_str().ok_or("non-utf8 path")?,
            "libs/sub",
        ],
    )?;
    run_git_cmd(
        &parent,
        &[
            "config",
            "--file",
            ".gitmodules",
            "submodule.libs/sub.ignore",
            "all",
        ],
    )?;
    // Also record an uninitialized submodule entry (empty dir, no .git) to ensure we skip it.
    fs::create_dir_all(parent.join("libs/uninit"))?;
    run_git_cmd(
        &parent,
        &[
            "config",
            "--file",
            ".gitmodules",
            "submodule.libs/uninit.path",
            "libs/uninit",
        ],
    )?;
    run_git_cmd(&parent, &["add", ".gitmodules"])?;
    run_git_cmd(&parent, &["commit", "-m", "add submodule"])?;

    // Modify a file inside the submodule.
    fs::write(parent.join("libs/sub/lib.rs"), "pub fn v() -> i32 { 2 }\n")?;
    fs::write(parent.join("libs/sub/new.rs"), "// untracked\n")?;

    let parent_repo = GitRepo::discover(&parent)?;
    let parent_summary = parent_repo.status()?;
    // Parent status hides it because of `ignore = all`.
    assert_eq!(parent_summary.unstaged, Vec::new());

    let subs = parent_repo.discover_submodules(&[]);
    assert_eq!(subs.len(), 1);
    let (info, sub_repo) = subs.first().ok_or("missing discovered submodule")?;
    assert_eq!(info.rel_path, "libs/sub");
    assert_eq!(sub_repo.root(), parent.join("libs/sub").canonicalize()?);

    let sub_summary = sub_repo.status()?;
    assert_eq!(sub_summary.unstaged.len(), 1);
    assert_eq!(sub_summary.untracked.len(), 1);

    // Timed git helper succeeds on fast commands and aborts hung commands cleanly.
    let fast = parent_repo.run_git_with_timeout(
        &["rev-parse", "--is-inside-work-tree"],
        std::time::Duration::from_secs(5),
    )?;
    assert_eq!(String::from_utf8_lossy(&fast).trim(), "true");
    let timed_out = parent_repo.run_git_with_timeout(
        &["-c", "alias.hang=!sleep 5", "hang"],
        std::time::Duration::from_millis(100),
    );
    assert!(timed_out.is_err());
    Ok(())
}
