use super::{Error, GitRepo, fs, run_setup_git, tempdir};

#[test]
fn sync_auto_publishes_and_handles_rebase_autostash_and_ahead_zero() -> Result<(), Box<dyn Error>> {
    let remote = tempdir()?;
    let local = tempdir()?;
    let other = tempdir()?;
    let remote_path = remote.path().to_str().ok_or("remote path is not UTF-8")?;
    let other_path = other.path().to_str().ok_or("clone path is not UTF-8")?;

    run_setup_git(remote.path(), &["init", "--bare", "-b", "main"])?;
    run_setup_git(local.path(), &["init", "-b", "main"])?;
    run_setup_git(local.path(), &["config", "core.autocrlf", "false"])?;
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
