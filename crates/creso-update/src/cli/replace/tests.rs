use std::error::Error;

use super::*;

type TestResult = Result<(), Box<dyn Error>>;

fn names(folder: &Path) -> io::Result<Vec<String>> {
    let mut names = fs::read_dir(folder)?
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<Vec<_>>>()?;
    names.sort();
    Ok(names)
}

#[test]
fn a_replaced_program_leaves_nothing_behind() -> TestResult {
    let dir = tempfile::tempdir()?;
    let (new, program) = (dir.path().join("new"), dir.path().join("cresocli.exe"));
    fs::write(&program, "one")?;
    for text in ["two", "three"] {
        fs::write(&new, text)?;
        replace_running(&new, &program)?;
        assert_eq!(fs::read_to_string(&program)?, text);
        assert_eq!(names(dir.path())?, ["cresocli.exe"]);
    }
    Ok(())
}

#[test]
fn a_failed_replacement_puts_the_old_program_back() -> TestResult {
    let dir = tempfile::tempdir()?;
    let program = dir.path().join("cresocli.exe");
    fs::write(&program, "old")?;
    assert!(replace_running(&dir.path().join("no-such-file"), &program).is_err());
    assert_eq!(fs::read_to_string(&program)?, "old");
    assert_eq!(names(dir.path())?, ["cresocli.exe"]);
    Ok(())
}

#[test]
fn a_name_that_is_taken_is_not_used_again() -> TestResult {
    let dir = tempfile::tempdir()?;
    let program = dir.path().join("cresocli.exe");
    fs::write(&program, "old")?;
    // Stands for a file that cannot be deleted because it runs.
    fs::create_dir(dir.path().join(".cresocli.exe.old"))?;
    let old = move_aside(&program)?;
    assert_eq!(old, dir.path().join(".cresocli.exe.old1"));
    clean_replaced(&program);
    assert_eq!(names(dir.path())?, [".cresocli.exe.old"]);
    Ok(())
}

#[cfg(windows)]
#[test]
fn a_running_program_is_replaced_and_deleted_after_it_ended() -> TestResult {
    use std::process::{Command, Stdio};

    let dir = tempfile::tempdir()?;
    let (new, program) = (dir.path().join("new"), dir.path().join("cresocli.exe"));
    let windows = std::env::var_os("SystemRoot").ok_or("no SystemRoot")?;
    fs::copy(Path::new(&windows).join(r"System32\cmd.exe"), &program)?;
    fs::write(&new, "new")?;
    // Waits for input until it is ended.
    let mut running = Command::new(&program)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let replaced = replace(&new, &program);
    let during = names(dir.path());
    running.kill()?;
    running.wait()?;
    replaced?;
    assert_eq!(during?, [".cresocli.exe.old", "cresocli.exe"]);
    assert_eq!(fs::read_to_string(&program)?, "new");
    clean_replaced(&program);
    assert_eq!(names(dir.path())?, ["cresocli.exe"]);
    Ok(())
}
