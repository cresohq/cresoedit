use std::error::Error;
use std::fs;
use std::path::PathBuf;

use super::{empty_folders, is_missing_or_empty, move_file, plain_relative, remove_listed, walk};

#[test]
fn only_names_inside_the_folder_are_plain() {
    assert_eq!(
        plain_relative("bin/cresoedit.exe"),
        Some(PathBuf::from("bin/cresoedit.exe"))
    );
    for bad in [
        "",
        "..",
        "a/../../x",
        "/etc/x",
        "C:/x",
        "C:x",
        r"a\..\x",
        r"\\server\share\x",
        "./",
    ] {
        assert_eq!(plain_relative(bad), None, "{bad}");
    }
}

#[test]
fn listed_files_go_and_everything_else_stays() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("app");
    fs::create_dir_all(dir.join("bin"))?;
    fs::create_dir_all(dir.join("empty/deeper"))?;
    fs::write(dir.join("bin/tool.exe"), "x")?;
    fs::write(dir.join("app.exe"), "x")?;
    fs::write(dir.join("notes.txt"), "mine")?;
    let outside = temp.path().join("outside.txt");
    fs::write(&outside, "keep")?;
    let failed = remove_listed(
        &dir,
        &[
            "bin/tool.exe".into(),
            "app.exe".into(),
            "../outside.txt".into(),
            "missing".into(),
        ],
    );
    assert_eq!(failed, Vec::<PathBuf>::new());
    assert_eq!(walk(&dir)?, vec!["notes.txt".to_owned()]);
    assert!(outside.is_file(), "a name leaving the folder is skipped");
    assert!(
        !dir.join("bin").exists(),
        "a folder emptied by the removal goes"
    );
    assert!(
        dir.join("empty/deeper").is_dir(),
        "a folder the user made stays"
    );
    assert_eq!(empty_folders(&dir)?, vec!["empty/deeper".to_owned()]);
    fs::remove_dir(dir.join("empty/deeper"))?;
    fs::remove_dir(dir.join("empty"))?;

    fs::remove_file(dir.join("notes.txt"))?;
    remove_listed(&dir, &[]);
    assert!(!dir.exists(), "the folder goes once it is empty");
    Ok(())
}

#[test]
fn moving_never_replaces_a_file() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let (from, to) = (temp.path().join("from"), temp.path().join("to"));
    fs::create_dir_all(from.join("sub"))?;
    fs::create_dir_all(&to)?;
    fs::write(from.join("sub/a.txt"), "old")?;
    fs::write(from.join("b.txt"), "old")?;
    fs::write(to.join("b.txt"), "new")?;
    assert!(move_file(&from, &to, "sub/a.txt")?);
    assert!(!move_file(&from, &to, "b.txt")?);
    assert_eq!(fs::read_to_string(to.join("sub/a.txt"))?, "old");
    assert_eq!(fs::read_to_string(to.join("b.txt"))?, "new");
    assert_eq!(fs::read_to_string(from.join("b.txt"))?, "old");
    assert!(is_missing_or_empty(&temp.path().join("none"))?);
    assert!(!is_missing_or_empty(&to)?);
    let hollow = temp.path().join("hollow");
    fs::create_dir_all(hollow.join("addons/deeper"))?;
    assert!(is_missing_or_empty(&hollow)?, "only empty folders inside");
    Ok(())
}

#[cfg(windows)]
#[test]
fn a_junction_inside_is_neither_entered_nor_emptied() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("app");
    let elsewhere = temp.path().join("elsewhere");
    fs::create_dir_all(&dir)?;
    fs::create_dir_all(elsewhere.join("inner"))?;
    fs::write(elsewhere.join("inner/data.txt"), "precious")?;
    let link = dir.join("link");
    let status = std::process::Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(&link)
        .arg(&elsewhere)
        .status()?;
    assert!(status.success());
    assert_eq!(walk(&dir)?, vec!["link".to_owned()]);
    remove_listed(&dir, &["link/inner/data.txt".into()]);
    assert!(elsewhere.join("inner/data.txt").is_file());
    fs::remove_dir(&link)?;
    Ok(())
}
