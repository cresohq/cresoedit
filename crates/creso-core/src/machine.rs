//! Which machine this is, as the operating system names it.

use std::process::Command;
use std::time::Duration;

use crate::tool_install::read_output;

const ANSWERS_WITHIN: Duration = Duration::from_secs(10);

/// The name the operating system gave this machine when it was set up. It tells a copy of the
/// user's files on another machine from the original. Blocking. `None` when the system does not
/// say it.
#[must_use]
pub fn machine_id() -> Option<String> {
    if cfg!(target_os = "linux") {
        return std::fs::read_to_string("/etc/machine-id")
            .inspect_err(|error| tracing::warn!(%error, "Could not tell which machine this is"))
            .ok()
            .and_then(|text| named(text.trim()));
    }
    let (mut command, key) = if cfg!(target_os = "macos") {
        let mut command = Command::new("/usr/sbin/ioreg");
        command.args(["-rd1", "-c", "IOPlatformExpertDevice"]);
        (command, "\"IOPlatformUUID\"")
    } else if cfg!(windows) {
        let mut command = Command::new("reg");
        command.args([
            "query",
            r"HKLM\SOFTWARE\Microsoft\Cryptography",
            "/v",
            "MachineGuid",
        ]);
        (command, "MachineGuid")
    } else {
        return None;
    };
    let output = read_output(&mut command, ANSWERS_WITHIN)
        .inspect_err(|error| tracing::warn!(%error, "Could not tell which machine this is"))
        .ok()?;
    value_of(key, &String::from_utf8_lossy(&output))
}

/// The last word of the line with `key`.
fn value_of(key: &str, output: &str) -> Option<String> {
    let line = output.lines().find(|line| line.contains(key))?;
    named(line.split_whitespace().last()?.trim_matches('"'))
}

fn named(id: &str) -> Option<String> {
    let id = id.to_ascii_lowercase();
    let fits = id.len() >= 32
        && id
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-');
    fits.then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_is_read_from_what_each_system_prints() {
        let id = "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0";
        let mac = format!(
            "+-o J314s  <class IOPlatformExpertDevice>\n      \"IOPlatformUUID\" = \"{}\"\n",
            id.to_uppercase()
        );
        let windows = format!("\r\nHKEY_LOCAL_MACHINE\\X\r\n    MachineGuid    REG_SZ    {id}\r\n");
        assert_eq!(value_of("\"IOPlatformUUID\"", &mac).as_deref(), Some(id));
        assert_eq!(value_of("MachineGuid", &windows).as_deref(), Some(id));
        assert_eq!(value_of("MachineGuid", "MachineGuid  REG_SZ  x"), None);
        assert_eq!(named("uninitialized"), None);
    }

    #[test]
    fn this_machine_keeps_its_name() {
        assert_eq!(machine_id(), machine_id());
        // Containers may have none.
        if cfg!(any(target_os = "macos", windows)) {
            assert!(machine_id().is_some());
        }
    }
}
