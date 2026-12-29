use super::*;

const PATCH: &str = "@@ -1,3 +1,3 @@\n header\n-before\n+after\n footer\n";

fn change(path: &str, kind: ChangeKind, diff: &str) -> FileChange {
    FileChange {
        path: PathBuf::from(path),
        kind,
        diff: diff.to_owned(),
    }
}

fn turn(changes: Vec<FileChange>) -> CodexCheckpoint {
    CodexCheckpoint {
        thread_id: String::from("thread"),
        turn_id: String::from("turn"),
        changes,
        untracked_tools: false,
    }
}

#[test]
fn rejects_missing_or_mixed_thread_boundaries() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let protected = BTreeSet::new();
    let first = turn(Vec::new());
    let other = CodexCheckpoint {
        thread_id: "other-thread".into(),
        ..turn(Vec::new())
    };
    assert!(RewindPlan::preview(root.path(), &[], &protected).is_err());
    assert!(RewindPlan::preview(root.path(), &[first, other], &protected).is_err());
    Ok(())
}

#[test]
fn skips_files_that_become_dirty_before_apply() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().canonicalize()?.join("note.txt");
    fs::write(&path, "created\n")?;
    let checkpoint = CodexCheckpoint {
        untracked_tools: true,
        ..turn(vec![change("note.txt", ChangeKind::Create, "created\n")])
    };
    let plan = RewindPlan::preview(root.path(), &[checkpoint], &BTreeSet::new())?;
    assert!(plan.summary().has_untracked_tools);
    assert_eq!(plan.file_count(), 1);
    let result = plan.apply(&BTreeSet::from([path.clone()]));
    assert_eq!(result.restored, Vec::<PathBuf>::new());
    assert_eq!(result.late_conflicts.len(), 1);
    assert_eq!(fs::read_to_string(path)?, "created\n");
    Ok(())
}

#[test]
fn restores_other_files_and_preserves_parallel_changes() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let safe = root.path().join("safe.txt");
    let conflict = root.path().join("conflict.txt");
    let dirty = root.path().join("dirty.txt");
    let created = root.path().join("created.txt");
    fs::write(&safe, "header\nafter\nfooter\nother agent's new line\n")?;
    fs::write(&conflict, "header\nsomeone else's edit\nfooter\n")?;
    fs::write(&dirty, "header\nafter\nfooter\n")?;
    fs::write(&created, "new\n")?;

    let plan = RewindPlan::preview(
        root.path(),
        &[turn(vec![
            change("safe.txt", ChangeKind::Update, PATCH),
            change("conflict.txt", ChangeKind::Update, PATCH),
            change("dirty.txt", ChangeKind::Update, PATCH),
            change("created.txt", ChangeKind::Create, "new\n"),
            change("deleted.txt", ChangeKind::Delete, "deleted\n"),
        ])],
        &BTreeSet::from([dirty.clone()]),
    )?;
    assert_eq!(plan.file_count(), 3);
    assert_eq!(plan.summary().conflicts.len(), 2);
    let result = plan.apply(&BTreeSet::new());
    assert_eq!(result.restored.len(), 3);
    assert_eq!(result.late_conflicts, [] as [RewindConflict; 0]);
    assert_eq!(
        fs::read_to_string(safe)?,
        "header\nbefore\nfooter\nother agent's new line\n"
    );
    assert_eq!(
        fs::read_to_string(conflict)?,
        "header\nsomeone else's edit\nfooter\n"
    );
    assert_eq!(fs::read_to_string(dirty)?, "header\nafter\nfooter\n");
    assert!(!created.exists());
    assert_eq!(
        fs::read_to_string(root.path().join("deleted.txt"))?,
        "deleted\n"
    );
    Ok(())
}

#[test]
fn rejects_changes_after_preview_and_before_write() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let precheck = root.path().join("precheck.txt");
    let late = root.path().join("late.txt");
    for path in [&precheck, &late] {
        fs::write(path, "header\nafter\nfooter\n")?;
    }
    let mut plan = RewindPlan::preview(
        root.path(),
        &[turn(vec![
            change("precheck.txt", ChangeKind::Update, PATCH),
            change("late.txt", ChangeKind::Update, PATCH),
        ])],
        &BTreeSet::new(),
    )?;
    fs::write(&precheck, "later\n")?;
    plan.recheck(&BTreeSet::new());
    assert_eq!(plan.file_count(), 1);
    assert_eq!(plan.summary().conflicts.len(), 1);
    fs::write(&late, "later still\n")?;
    let result = plan.apply(&BTreeSet::new());
    assert_eq!(result.restored, [] as [PathBuf; 0]);
    assert_eq!(result.late_conflicts.len(), 1);
    assert_eq!(fs::read_to_string(precheck)?, "later\n");
    assert_eq!(fs::read_to_string(late)?, "later still\n");
    Ok(())
}

#[test]
fn reverses_later_turns_first_and_prefers_a_whole_file_conflict() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let linked = root.path().join("linked.txt");
    let final_patch = "@@ -1,3 +1,3 @@\n header\n-after\n+final\n footer\n";
    let turns = [
        turn(vec![change("linked.txt", ChangeKind::Update, PATCH)]),
        turn(vec![change("linked.txt", ChangeKind::Update, final_patch)]),
    ];
    fs::write(&linked, "header\nfinal\nfooter\n")?;
    assert_eq!(
        RewindPlan::preview(root.path(), &turns, &BTreeSet::new())?
            .apply(&BTreeSet::new())
            .restored
            .len(),
        1
    );
    assert_eq!(fs::read_to_string(&linked)?, "header\nbefore\nfooter\n");

    let conflicting = "@@ -1,3 +1,3 @@\n header\n-other-agent\n+final\n footer\n";
    let later = turn(vec![change("linked.txt", ChangeKind::Update, conflicting)]);
    fs::write(&linked, "header\nfinal\nfooter\n")?;
    let plan = RewindPlan::preview(
        root.path(),
        &[
            turn(vec![change("linked.txt", ChangeKind::Update, PATCH)]),
            later,
        ],
        &BTreeSet::new(),
    )?;
    assert_eq!(plan.summary().conflicts.len(), 1);
    assert_eq!(plan.file_count(), 0);
    assert_eq!(fs::read_to_string(linked)?, "header\nfinal\nfooter\n");
    Ok(())
}

#[cfg(unix)]
#[test]
fn rejects_entries_outside_the_project_and_symlinks() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let outside = tempfile::NamedTempFile::new()?;
    std::os::unix::fs::symlink(outside.path(), root.path().join("link.txt"))?;
    let plan = RewindPlan::preview(
        root.path(),
        &[turn(vec![
            change("../escape.txt", ChangeKind::Delete, "old\n"),
            change("link.txt", ChangeKind::Update, PATCH),
        ])],
        &BTreeSet::new(),
    )?;
    assert_eq!(plan.summary().conflicts.len(), 2);
    assert_eq!(plan.file_count(), 0);
    Ok(())
}

#[test]
fn rewinds_a_file_whose_name_is_near_the_length_limit() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let name = format!("{}.txt", "n".repeat(246));
    assert_eq!(name.len(), 250);
    let path = root.path().join(&name);
    fs::write(&path, "header\nafter\nfooter\n")?;

    let plan = RewindPlan::preview(
        root.path(),
        &[turn(vec![change(&name, ChangeKind::Update, PATCH)])],
        &BTreeSet::new(),
    )?;
    let result = plan.apply(&BTreeSet::new());

    assert_eq!(result.late_conflicts, [] as [RewindConflict; 0]);
    assert_eq!(result.restored.len(), 1);
    assert_eq!(fs::read_to_string(&path)?, "header\nbefore\nfooter\n");
    let names = fs::read_dir(root.path())?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<io::Result<Vec<_>>>()?;
    assert_eq!(names, [std::ffi::OsString::from(name)]);
    Ok(())
}

#[test]
fn a_deleted_file_is_not_recreated_over_one_that_appeared_after_the_preview() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("gone.txt");
    let plan = RewindPlan::preview(
        root.path(),
        &[turn(vec![change("gone.txt", ChangeKind::Delete, "old\n")])],
        &BTreeSet::new(),
    )?;
    fs::write(&path, "new\n")?;
    let result = plan.apply(&BTreeSet::new());
    assert_eq!(result.restored, [] as [PathBuf; 0]);
    assert_eq!(result.late_conflicts.len(), 1);
    assert_eq!(fs::read_to_string(&path)?, "new\n");
    Ok(())
}

#[cfg(unix)]
#[test]
fn rewinding_keeps_hard_links_extended_attributes_and_permissions() -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

    let root = tempfile::tempdir()?;
    let linked = root.path().join("linked.txt");
    let other = root.path().join("other-link.txt");
    let tagged = root.path().join("tagged.sh");
    for path in [&linked, &tagged] {
        fs::write(path, "header\nafter\nfooter\n")?;
    }
    fs::hard_link(&linked, &other)?;
    fs::set_permissions(&tagged, Permissions::from_mode(0o750))?;
    let name = "user.creso.test";
    let xattrs = xattr::set(&tagged, name, b"Red").is_ok();

    let plan = RewindPlan::preview(
        root.path(),
        &[turn(vec![
            change("linked.txt", ChangeKind::Update, PATCH),
            change("tagged.sh", ChangeKind::Update, PATCH),
        ])],
        &BTreeSet::new(),
    )?;
    let result = plan.apply(&BTreeSet::new());

    assert_eq!(result.late_conflicts, [] as [RewindConflict; 0]);
    assert_eq!(fs::read_to_string(&other)?, "header\nbefore\nfooter\n");
    assert_eq!(fs::metadata(&linked)?.nlink(), 2);
    assert_eq!(fs::read_to_string(&tagged)?, "header\nbefore\nfooter\n");
    assert_eq!(fs::metadata(&tagged)?.permissions().mode() & 0o7777, 0o750);
    if xattrs {
        assert_eq!(xattr::get(&tagged, name)?, Some(b"Red".to_vec()));
    }
    Ok(())
}
