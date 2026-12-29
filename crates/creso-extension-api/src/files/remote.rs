//! Files on SSH hosts, which an extension cannot open or save as local files.

use std::path::Path;

/// Whether `path` names a file on an SSH host. CresoEdit writes such paths as
/// `ssh://<host>/<absolute path>`. Refuse them with a clear message: opened as a local path,
/// they name nothing or the wrong file.
pub fn is_remote(path: &Path) -> bool {
    let separator = |c| c == '/' || (cfg!(windows) && c == '\\');
    // `ssh:host` without a slash is a relative local name.
    let Some(rest) = path
        .to_str()
        .and_then(|text| text.strip_prefix("ssh:"))
        .filter(|rest| rest.starts_with(separator))
    else {
        return false;
    };
    let host = rest
        .trim_start_matches(separator)
        .split(separator)
        .next()
        .unwrap_or_default();
    !host.is_empty()
        && !host.starts_with('-')
        && !host
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::is_remote;

    #[test]
    fn only_the_ssh_form_with_a_host_is_remote() {
        for (path, remote) in [
            ("ssh://devbox/home/me/a.bin", true),
            // Component-wise normalization drops the second slash.
            ("ssh:/devbox/home/me/a.bin", true),
            ("ssh://me@example.com", true),
            ("ssh:devbox/a.bin", false),
            ("ssh://", false),
            ("ssh://-oProxyCommand=x/a", false),
            ("ssh://two words/a", false),
            ("/home/me/ssh:/devbox/a.bin", false),
            ("a.bin", false),
        ] {
            assert_eq!(is_remote(Path::new(path)), remote, "{path}");
        }
    }
}
