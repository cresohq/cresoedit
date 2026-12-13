//! What CresoEdit knows about a connected host: who it logged in as, the platform, and which
//! tools are available there.

use std::collections::HashMap;

/// Resolved login target and capabilities of a connected host.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostInfo {
    /// User name on the host (`id -un`).
    pub user: String,
    /// Host name or address `ssh` connects to after applying `~/.ssh/config`.
    pub hostname: String,
    /// SSH port.
    pub port: u16,
    /// Operating system (`uname -s`, for example `Linux`).
    pub os: String,
    /// Machine architecture (`uname -m`).
    pub arch: String,
    /// The user's home folder on the host.
    pub home: String,
    /// The user's login shell on the host.
    pub login_shell: String,
    /// Whether `git` is installed.
    pub has_git: bool,
    /// Whether `rg` (ripgrep) is installed; searches fall back to `grep` without it.
    pub has_rg: bool,
    /// Whether CresoEdit's watcher helper is installed in the current version.
    pub helper_installed: bool,
}

impl HostInfo {
    /// The remote identity shown in the window: `user@hostname`, plus `:port` when it is not 22.
    pub fn identity(&self) -> String {
        let mut text = String::new();
        if !self.user.is_empty() {
            text.push_str(&self.user);
            text.push('@');
        }
        text.push_str(&self.hostname);
        if self.port != 0 && self.port != 22 {
            text.push(':');
            text.push_str(&self.port.to_string());
        }
        text
    }

    /// Whether the host runs Linux, the platform remote projects are built for.
    pub fn is_linux(&self) -> bool {
        self.os.eq_ignore_ascii_case("linux")
    }
}

/// Reads `user`, `hostname`, and `port` from the output of `ssh -G <host>`.
pub(crate) fn apply_ssh_g(info: &mut HostInfo, output: &str) {
    for line in output.lines() {
        let Some((key, value)) = line.split_once(' ') else {
            continue;
        };
        match key {
            "user" => value.trim().clone_into(&mut info.user),
            "hostname" => value.trim().clone_into(&mut info.hostname),
            "port" => info.port = value.trim().parse().unwrap_or(22),
            _ => {}
        }
    }
}

/// Script that prints the facts [`apply_probe`] reads, one `key=value` per line.
pub(crate) fn probe_script(helper_path: &str, helper_version_line: &str) -> String {
    format!(
        r#"echo "os=$(uname -s 2>/dev/null)"
echo "arch=$(uname -m 2>/dev/null)"
echo "user=$(id -un 2>/dev/null)"
echo "home=$HOME"
for t in git rg; do command -v "$t" >/dev/null 2>&1 && echo "has=$t"; done
if [ -f "$HOME"/{helper_path} ] && grep -qF {version} "$HOME"/{helper_path} 2>/dev/null; then echo helper=1; fi
"#,
        helper_path = crate::quote::sh_quote(helper_path),
        version = crate::quote::sh_quote(helper_version_line),
    )
}

/// Applies the `key=value` lines of [`probe_script`].
pub(crate) fn apply_probe(info: &mut HostInfo, output: &str) {
    let values: HashMap<&str, Vec<&str>> = output
        .lines()
        .filter_map(|line| line.split_once('='))
        .fold(HashMap::new(), |mut map, (key, value)| {
            map.entry(key).or_default().push(value.trim());
            map
        });
    let first = |key: &str| {
        values
            .get(key)
            .and_then(|list| list.first())
            .map_or_else(String::new, |value| (*value).to_owned())
    };
    info.os = first("os");
    info.arch = first("arch");
    let user = first("user");
    if !user.is_empty() {
        info.user = user;
    }
    info.home = first("home");
    let tools = values.get("has").cloned().unwrap_or_default();
    info.has_git = tools.contains(&"git");
    info.has_rg = tools.contains(&"rg");
    info.helper_installed = first("helper") == "1";
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::{LocalShell, Runner};

    #[test]
    fn reads_ssh_g_output() {
        let mut info = HostInfo::default();
        apply_ssh_g(
            &mut info,
            "host devbox\nuser me\nhostname 10.0.0.5\nport 2222\nidentityfile ~/.ssh/id\n",
        );
        assert_eq!(info.identity(), "me@10.0.0.5:2222");
        info.port = 22;
        assert_eq!(info.identity(), "me@10.0.0.5");
    }

    #[test]
    fn reads_probe_output() {
        let mut info = HostInfo {
            user: "config-user".into(),
            ..HostInfo::default()
        };
        apply_probe(
            &mut info,
            "os=Linux\narch=x86_64\nuser=me\nhome=/home/me\nhas=git\nhelper=1\n",
        );
        assert!(info.is_linux());
        assert_eq!(info.user, "me");
        assert_eq!(info.home, "/home/me");
        assert!(info.has_git && !info.has_rg && info.helper_installed);
    }

    #[test]
    fn probe_script_runs_in_sh() -> Result<(), crate::SshError> {
        let output = LocalShell.run(&probe_script(".cache/none/helper.sh", "# v1"), None)?;
        let mut info = HostInfo::default();
        apply_probe(&mut info, &String::from_utf8_lossy(&output.stdout));
        assert_ne!(info.os, "");
        assert!(info.home.starts_with('/'));
        assert!(!info.helper_installed);
        Ok(())
    }
}
