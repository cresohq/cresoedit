use super::{Error, GitRepo, commit, compute_gutter_marks, fs, lossy, run_setup_git, tempdir};
use std::os::windows::fs::OpenOptionsExt;

#[test]
fn windows_checkout_paths_and_line_endings() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let root = dir.path().join("Ångström project");
    let nested = root.join("資料");
    fs::create_dir_all(&nested)?;
    run_setup_git(&root, &["init", "-b", "main"])?;
    run_setup_git(&root, &["config", "core.autocrlf", "true"])?;
    let repo = GitRepo::discover(&nested)?;
    assert_eq!(repo.root(), root.canonicalize()?);
    repo.set_local_identity("Creso Test", "test@example.invalid")?;
    assert_eq!(repo.identity()?.email, "test@example.invalid");
    let path = "資料/Note one.txt";
    let file = root.join(path);
    let original = "first\r\nsecond\r\n";
    fs::write(&file, original)?;
    assert_eq!(repo.relative_path(&file).as_deref(), Some(path));
    assert_eq!(
        repo.status()?.untracked.first().map(|e| e.path.as_str()),
        Some(path)
    );
    repo.stage_file(path)?;
    commit(&repo, "base")?;
    let head = String::from_utf8(repo.head_file_bytes(path)?.ok_or("missing HEAD file")?)?;
    assert_eq!(head, "first\nsecond\n");
    assert_eq!(compute_gutter_marks(&head, original), Vec::new());
    let edited = "first\r\nchanged\r\n";
    fs::write(&file, edited)?;
    let marks = compute_gutter_marks(&head, edited);
    assert_eq!(marks.len(), 1);
    assert_eq!(
        marks.first().map(|m| m.byte_range.clone()),
        Some(7..edited.len())
    );
    assert!(
        repo.diff_file_with(path, false, false, lossy)?
            .contains("+changed")
    );
    {
        let _lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)?;
        assert!(repo.discard_file(path, false).is_err());
    }
    assert_eq!(fs::read_to_string(&file)?, edited);
    repo.discard_file(path, false)?;
    assert_eq!(fs::read_to_string(&file)?, original);
    let renamed = "資料/note one.txt";
    run_setup_git(&root, &["mv", "-f", path, renamed])?;
    let status = repo.status()?;
    let entry = status.staged.first().ok_or("missing rename")?;
    assert_eq!(entry.path, renamed);
    assert_eq!(entry.original_path.as_deref(), Some(path));
    Ok(())
}
