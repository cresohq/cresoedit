//! The Windows user this process runs as, and access rules that let in nobody else.
//!
//! The rules name the user and not the owner of the object: what a process with administrator
//! rights creates belongs to all administrators.

#[cfg(windows)]
use std::{
    io::{self, Read as _},
    os::windows::process::CommandExt as _,
    path::PathBuf,
    process::{Command, Stdio},
    sync::OnceLock,
    time::Duration,
};

#[cfg(windows)]
use wait_timeout::ChildExt as _;

#[cfg(windows)]
use crate::child_env::CREATE_NO_WINDOW;

/// Bounded wait for the one-time `whoami` lookup.
#[cfg(windows)]
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(5);

/// Security descriptor (SDDL) of the pipe: a protected DACL that grants full access to `sid`
/// only. No inherited entries, no Everyone or Anonymous read access, no other users.
#[must_use]
pub fn user_only_sddl(sid: &str) -> String {
    format!("D:P(A;;GA;;;{sid})")
}

/// Reads the user SID from the output of `whoami /user /fo csv /nh`
/// (`"machine\user","S-1-5-21-…"`).
fn parse_whoami_sid(output: &str) -> Option<String> {
    let line = output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let field = line.rsplit(',').next()?.trim().trim_matches('"');
    is_sid(field).then(|| field.to_owned())
}

/// Whether `value` is a string SID such as `S-1-5-21-1-2-3-1001` (digits between single dashes).
fn is_sid(value: &str) -> bool {
    value.strip_prefix("S-1-").is_some_and(|rest| {
        let mut parts = rest.split('-');
        parts.clone().count() >= 2
            && parts.all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    })
}

/// SID of the user running CresoEdit, looked up once per process.
///
/// # Errors
/// When Windows does not tell it in time.
#[cfg(windows)]
pub fn current_user_sid() -> io::Result<String> {
    static SID: OnceLock<String> = OnceLock::new();
    if let Some(sid) = SID.get() {
        return Ok(sid.clone());
    }
    let sid = query_user_sid()?;
    Ok(SID.get_or_init(|| sid).clone())
}

/// Asks `%SystemRoot%\System32\whoami.exe` for the current user's SID (no `PATH` lookup).
#[cfg(windows)]
fn query_user_sid() -> io::Result<String> {
    let system_root =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let mut child = Command::new(system_root.join("System32").join("whoami.exe"))
        .args(["/user", "/fo", "csv", "/nh"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    let Some(status) = child.wait_timeout(LOOKUP_TIMEOUT)? else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "whoami did not answer in time",
        ));
    };
    let mut output = Vec::new();
    if let Some(mut stdout) = child.stdout.take() {
        stdout.read_to_end(&mut output)?;
    }
    if !status.success() {
        return Err(io::Error::other("whoami could not read the current user"));
    }
    parse_whoami_sid(&String::from_utf8_lossy(&output)).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "whoami returned no valid user SID",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sddl_grants_only_the_given_user() {
        assert_eq!(
            user_only_sddl("S-1-5-21-10-20-30-1001"),
            "D:P(A;;GA;;;S-1-5-21-10-20-30-1001)"
        );
    }

    #[test]
    fn whoami_output_yields_the_sid() {
        let output = "\r\n\"desktop-1\\benne\",\"S-1-5-21-111-222-333-1001\"\r\n";
        assert_eq!(
            parse_whoami_sid(output).as_deref(),
            Some("S-1-5-21-111-222-333-1001")
        );
    }

    #[test]
    fn whoami_output_without_a_valid_sid_is_rejected() {
        for output in [
            "",
            "\"desktop-1\\benne\"",
            "\"desktop-1\\benne\",\"S-1-\"",
            "\"desktop-1\\benne\",\"S-1-5--21\"",
            "\"desktop-1\\benne\",\"S-1-5-21-\"",
            "\"desktop-1\\benne\",\"S-1-5-21-1);(A;;GA;;;WD\"",
            "\"desktop-1\\benne\",\"X-1-5-21-1\"",
        ] {
            assert_eq!(parse_whoami_sid(output), None, "{output}");
        }
    }
}
