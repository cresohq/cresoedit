#![expect(
    clippy::disallowed_methods,
    reason = "tests set up throwaway folders synchronously"
)]

use std::fs;
use std::path::PathBuf;

use creso_core::canonicalize_project_path;

use super::read_targets;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn paths_are_sorted_into_folders_files_and_unreadable_paths() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = canonicalize_project_path(temp.path());
    let project = root.join("project");
    fs::create_dir(&project)?;
    let file = project.join("main.rs");
    fs::write(&file, "fn main() {}")?;
    let missing = root.join("no-folder").join("missing.txt");

    let targets = read_targets(vec![
        project.clone(),
        file.clone(),
        missing.clone(),
        file.clone(),
        project.clone(),
    ]);

    assert_eq!(targets.dirs, vec![project]);
    assert_eq!(targets.files, vec![file]);
    assert_eq!(targets.new_files, Vec::<PathBuf>::new());
    assert_eq!(targets.unreadable, vec![missing]);
    Ok(())
}

#[test]
fn a_missing_text_file_in_an_existing_folder_is_a_new_file() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = canonicalize_project_path(temp.path());
    let notes = root.join("notes.txt");
    let script = root.join("build");
    let image = root.join("logo.png");
    let pdf = root.join("paper.pdf");

    let targets = read_targets(vec![
        notes.clone(),
        script.clone(),
        notes.clone(),
        image.clone(),
        pdf.clone(),
    ]);

    // New files open like other files, as empty tabs; an image or PDF cannot start out empty.
    assert_eq!(targets.files, vec![notes.clone(), script.clone()]);
    assert_eq!(targets.new_files, vec![notes, script]);
    assert_eq!(targets.unreadable, vec![image, pdf]);
    assert_eq!(targets.dirs, Vec::<PathBuf>::new());
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_new_file_in_a_linked_folder_gets_the_path_of_its_real_folder() -> TestResult {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir()?;
    let root = canonicalize_project_path(temp.path());
    let project = root.join("project");
    fs::create_dir(&project)?;
    let link = root.join("link");
    symlink(&project, &link)?;

    let targets = read_targets(vec![link.join("new.rs")]);

    assert_eq!(targets.files, vec![project.join("new.rs")]);
    assert_eq!(targets.new_files, vec![project.join("new.rs")]);
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_file_in_a_linked_folder_gets_the_path_of_its_real_folder() -> TestResult {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir()?;
    let root = canonicalize_project_path(temp.path());
    let project = root.join("project");
    fs::create_dir(&project)?;
    let file = project.join("main.rs");
    fs::write(&file, "fn main() {}")?;
    let linked_folder = root.join("link");
    symlink(&project, &linked_folder)?;
    let linked_file = root.join("alias.rs");
    symlink(&file, &linked_file)?;

    let targets = read_targets(vec![
        linked_folder.join("main.rs"),
        file.clone(),
        linked_folder,
        linked_file.clone(),
    ]);

    // Both spellings of the file are one tab, in the folder the project's window knows. A link
    // to a file keeps its own name.
    assert_eq!(targets.files, vec![file, linked_file]);
    assert_eq!(targets.dirs, vec![project]);
    assert_eq!(targets.unreadable, Vec::<PathBuf>::new());
    Ok(())
}
