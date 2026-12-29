use std::error::Error;
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;

use super::*;

type TestResult = Result<(), Box<dyn Error>>;

/// Asks a shell whose settings are `settings`; it runs the command it gets like any shell.
fn ask_shell(settings: &str, timeout: Duration) -> Result<Option<Vec<PathBuf>>, Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let shell = dir.path().join("shell");
    let script = format!(
        "#!/bin/sh\n{settings}\nfor last in \"$@\"; do :; done\nexec /bin/sh -c \"$last\"\n"
    );
    fs::write(&shell, script)?;
    fs::set_permissions(&shell, Permissions::from_mode(0o755))?;
    Ok(ask(shell.as_os_str(), timeout))
}

#[test]
fn takes_the_path_the_users_settings_make() -> TestResult {
    let dirs = ask_shell(
        "echo 'Welcome back!'\nPATH=\"/my tools/bin:/usr/bin:/bin\"; export PATH",
        SHELL_TIMEOUT,
    )?;
    let expected = ["/my tools/bin", "/usr/bin", "/bin"].map(PathBuf::from);
    assert_eq!(dirs, Some(expected.to_vec()));
    Ok(())
}

#[test]
fn a_shell_that_does_not_answer_says_nothing() -> TestResult {
    assert_eq!(ask_shell("exit 0", SHELL_TIMEOUT)?, None);
    assert_eq!(ask_shell("exit 3", SHELL_TIMEOUT)?, None);
    assert_eq!(ask_shell("sleep 60", Duration::from_millis(200))?, None);
    assert_eq!(ask(OsStr::new("/no/such/shell"), SHELL_TIMEOUT), None);
    Ok(())
}
