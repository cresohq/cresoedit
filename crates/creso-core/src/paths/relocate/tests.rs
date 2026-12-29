use std::error::Error;
use std::fs;
use std::path::Path;

use super::{
    Relocation, copy_then_remove, legacy_moves, legacy_moves_in, partial_path, relocate,
    repair_worktree_link, repair_worktree_links_below,
};

type TestResult = Result<(), Box<dyn Error>>;

/// The old files belong to the installed app. On macOS and Windows its current ones are in the same
/// folder, so a debug build would take its session and Pilot store away.
#[test]
fn a_debug_build_moves_nothing() {
    assert_eq!(legacy_moves(true), []);
    assert_eq!(legacy_moves(false).len(), 4);
}

/// The bug in #268: these four lived in the config directory on Linux.
#[test]
fn session_pilot_devices_and_addons_leave_the_config_directory() {
    let moves = legacy_moves_in(
        Path::new("/c/cresoedit"),
        Path::new("/d/cresoedit"),
        Path::new("/s/cresoedit"),
    );
    let pairs: Vec<(&Path, &Path, bool)> = moves
        .iter()
        .map(|entry| {
            (
                entry.from.as_path(),
                entry.to.as_path(),
                entry.holds_worktrees,
            )
        })
        .collect();
    assert_eq!(
        pairs,
        [
            (
                Path::new("/c/cresoedit/session.toml"),
                Path::new("/s/cresoedit/session.toml"),
                false
            ),
            (
                Path::new("/c/cresoedit/pilot"),
                Path::new("/s/cresoedit/pilot"),
                true
            ),
            (
                Path::new("/c/cresoedit/remote-devices.json"),
                Path::new("/s/cresoedit/remote-devices.json"),
                false
            ),
            (
                Path::new("/c/cresoedit/addons"),
                Path::new("/d/cresoedit/addons"),
                false
            ),
        ]
    );
}

#[test]
fn moves_a_file_and_a_folder_into_a_new_parent() -> TestResult {
    let dir = tempfile::tempdir()?;
    let config = dir.path().join("config");
    fs::create_dir_all(config.join("pilot/app/worktrees"))?;
    fs::write(config.join("session.toml"), "schema_version = 1\n")?;
    fs::write(config.join("pilot/app/results.json"), "[]")?;

    let state = dir.path().join("state/cresoedit");
    assert_eq!(
        relocate(&config.join("session.toml"), &state.join("session.toml"))?,
        Relocation::Moved
    );
    assert_eq!(
        relocate(&config.join("pilot"), &state.join("pilot"))?,
        Relocation::Moved
    );
    assert_eq!(
        fs::read_to_string(state.join("session.toml"))?,
        "schema_version = 1\n"
    );
    assert_eq!(
        fs::read_to_string(state.join("pilot/app/results.json"))?,
        "[]"
    );
    assert!(state.join("pilot/app/worktrees").is_dir());
    assert!(!config.join("session.toml").exists());
    assert!(!config.join("pilot").exists());

    // A second start finds nothing left to move.
    assert_eq!(
        relocate(&config.join("session.toml"), &state.join("session.toml"))?,
        Relocation::NothingToMove
    );
    Ok(())
}

#[test]
fn keeps_both_when_the_target_exists_and_skips_same_paths() -> TestResult {
    let dir = tempfile::tempdir()?;
    let from = dir.path().join("old.json");
    let to = dir.path().join("new/old.json");
    fs::write(&from, "old")?;
    fs::create_dir_all(dir.path().join("new"))?;
    fs::write(&to, "new")?;

    assert_eq!(relocate(&from, &to)?, Relocation::TargetExists);
    assert_eq!(fs::read_to_string(&from)?, "old");
    assert_eq!(fs::read_to_string(&to)?, "new");
    assert_eq!(relocate(&from, &from)?, Relocation::NothingToMove);
    assert_eq!(fs::read_to_string(&from)?, "old");
    Ok(())
}

#[test]
fn copy_fallback_copies_everything_then_removes_the_source() -> TestResult {
    let dir = tempfile::tempdir()?;
    let from = dir.path().join("addons");
    fs::create_dir_all(from.join("color/bin"))?;
    fs::write(from.join("color/bin/tool"), "binary")?;
    fs::write(from.join("state.json"), "{}")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            from.join("color/bin/tool"),
            fs::Permissions::from_mode(0o755),
        )?;
        std::os::unix::fs::symlink("bin/tool", from.join("color/link"))?;
    }
    let to = dir.path().join("data/addons");
    fs::create_dir_all(dir.path().join("data"))?;
    // A partial copy left by an earlier, interrupted start is replaced.
    fs::create_dir_all(partial_path(&to).join("stale"))?;

    copy_then_remove(&from, &to)?;

    assert!(!from.exists());
    assert!(!partial_path(&to).exists());
    assert_eq!(fs::read_to_string(to.join("color/bin/tool"))?, "binary");
    assert_eq!(fs::read_to_string(to.join("state.json"))?, "{}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(to.join("color/bin/tool"))?
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
        assert_eq!(fs::read_link(to.join("color/link"))?, Path::new("bin/tool"));
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn failed_copy_keeps_the_source_and_leaves_no_partial_copy() -> TestResult {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir()?;
    let from = dir.path().join("pilot");
    fs::create_dir_all(&from)?;
    fs::write(from.join("a.json"), "a")?;
    let locked = from.join("locked.json");
    fs::write(&locked, "secret")?;
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000))?;
    if fs::read(&locked).is_ok() {
        // Running as root: permissions do not stop the copy.
        return Ok(());
    }
    let to = dir.path().join("state/pilot");
    fs::create_dir_all(dir.path().join("state"))?;

    assert!(copy_then_remove(&from, &to).is_err());
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o600))?;
    assert_eq!(fs::read_to_string(from.join("a.json"))?, "a");
    assert_eq!(fs::read_to_string(&locked)?, "secret");
    assert!(!to.exists());
    assert!(!partial_path(&to).exists());
    Ok(())
}

#[test]
fn repairs_the_repository_link_of_a_moved_worktree() -> TestResult {
    let dir = tempfile::tempdir()?;
    let admin = dir.path().join("repo/.git/worktrees/issue-7");
    fs::create_dir_all(&admin)?;
    let old_root = dir.path().join("config/pilot");
    let old = old_root.join("app/worktrees/issue-7");
    fs::write(
        admin.join("gitdir"),
        format!("{}\n", old.join(".git").display()),
    )?;

    let root = dir.path().join("state/pilot");
    let moved = root.join("app").join("worktrees").join("issue-7");
    fs::create_dir_all(&moved)?;
    fs::write(
        moved.join(".git"),
        format!(
            "gitdir: {}\n",
            admin.components().collect::<std::path::PathBuf>().display()
        ),
    )?;
    // Folders that are not linked worktrees are left alone.
    fs::create_dir_all(root.join("app/pr-worktrees/pr-1"))?;

    repair_worktree_links_below(&old_root, &root);
    assert_eq!(
        fs::read_to_string(admin.join("gitdir"))?,
        format!("{}\n", moved.join(".git").display())
    );
    assert!(!repair_worktree_link(&old, &moved)?);
    let plain = root.join("app/pr-worktrees/pr-1");
    assert!(!repair_worktree_link(&plain, &plain)?);
    Ok(())
}

/// `worktree.useRelativePaths`: the `.git` file only resolves from the old folder.
#[test]
fn repairs_a_relative_link_against_the_old_folder() -> TestResult {
    let dir = tempfile::tempdir()?;
    let admin = dir.path().join("repo/.git/worktrees/issue-3");
    fs::create_dir_all(&admin)?;
    fs::write(admin.join("gitdir"), "../../../../c/p/a/w/issue-3/.git\n")?;
    let old = dir.path().join("c/p/a/w/issue-3");
    let moved = dir.path().join("state/p/a/w/issue-3");
    fs::create_dir_all(&moved)?;
    fs::write(
        moved.join(".git"),
        "gitdir: ../../../../../repo/.git/worktrees/issue-3\n",
    )?;

    assert!(repair_worktree_link(&old, &moved)?);
    assert_eq!(
        fs::read_to_string(moved.join(".git"))?,
        format!(
            "gitdir: {}\n",
            admin.components().collect::<std::path::PathBuf>().display()
        )
    );
    assert_eq!(
        fs::read_to_string(admin.join("gitdir"))?,
        format!("{}\n", moved.join(".git").display())
    );
    Ok(())
}
