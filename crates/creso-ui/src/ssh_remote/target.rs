//! What the user typed in the connect dialog: the SSH destination and the remote folder.

use std::path::Path;

/// Most host suggestions shown under the Host field.
pub(crate) const MAX_SUGGESTIONS: usize = 6;

/// A host and folder to connect to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SshTarget {
    /// SSH destination as `ssh` takes it: a config alias, `host`, or `user@host`.
    pub(crate) host: String,
    /// Remote folder: absolute, `~`, `~/dir`, or relative to the home folder.
    pub(crate) folder: String,
}

/// Why the fields cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TargetError {
    MissingHost,
    InvalidHost,
    InvalidFolder,
}

impl TargetError {
    /// The message shown under the fields.
    pub(crate) const fn message(self) -> &'static str {
        match self {
            Self::MissingHost => "Enter a host from your SSH config or user@host.",
            Self::InvalidHost => {
                "That host name is not valid: it may not start with “-” or contain spaces or slashes."
            }
            Self::InvalidFolder => "The folder may not contain line breaks.",
        }
    }
}

/// Reads the Host and Folder fields.
///
/// The Host field also takes `host:/path` and `ssh://host/path`; a path there is used when the
/// Folder field is empty. Without either, the home folder (`~`) opens.
pub(crate) fn parse_target(host_field: &str, folder_field: &str) -> Result<SshTarget, TargetError> {
    let host_field = host_field.trim();
    if host_field.is_empty() {
        return Err(TargetError::MissingHost);
    }
    let (host, embedded) = split_destination(host_field);
    if !creso_ssh::path::is_valid_host(host) {
        return Err(TargetError::InvalidHost);
    }
    let folder_field = folder_field.trim();
    let folder = if folder_field.is_empty() {
        embedded.filter(|path| !path.is_empty()).unwrap_or("~")
    } else {
        folder_field
    };
    if folder.contains(['\n', '\r', '\0']) {
        return Err(TargetError::InvalidFolder);
    }
    Ok(SshTarget {
        host: host.to_owned(),
        folder: folder.to_owned(),
    })
}

/// Splits `ssh://host/path`, `host:path`, or a bare `host`.
fn split_destination(text: &str) -> (&str, Option<&str>) {
    if let Some(rest) = text.strip_prefix("ssh://") {
        // `ssh://host` names no folder (the home folder opens); `ssh://host/srv` does.
        return match rest.split_once('/') {
            Some((host, path)) if !path.is_empty() => (
                host,
                creso_ssh::path::RemotePath::parse_str(text).map(|remote| remote.client_path()),
            ),
            Some((host, _)) => (host, None),
            None => (rest, None),
        };
    }
    match text.split_once(':') {
        Some((host, path)) if path.starts_with(['/', '~']) => (host, Some(path)),
        _ => (text, None),
    }
}

/// The Host and Folder fields that reopen the remote project at `root`.
pub(crate) fn fields_for_root(root: &Path) -> Option<(String, String)> {
    let remote = creso_ssh::path::RemotePath::parse(root)?;
    Some((remote.host().to_owned(), remote.path().to_owned()))
}

/// Hosts from the SSH config that match what was typed (case-insensitive), prefix matches first.
pub(crate) fn suggestions<'a>(aliases: &'a [String], typed: &str) -> Vec<&'a str> {
    let typed = typed.trim().to_ascii_lowercase();
    let mut prefix = Vec::new();
    let mut inner = Vec::new();
    for alias in aliases {
        let lower = alias.to_ascii_lowercase();
        if lower == typed {
            continue;
        }
        if lower.starts_with(&typed) {
            prefix.push(alias.as_str());
        } else if lower.contains(&typed) {
            inner.push(alias.as_str());
        }
    }
    prefix.extend(inner);
    prefix.truncate(MAX_SUGGESTIONS);
    prefix
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(host: &str, folder: &str) -> SshTarget {
        SshTarget {
            host: host.to_owned(),
            folder: folder.to_owned(),
        }
    }

    #[test]
    fn reads_plain_hosts_and_folders() {
        assert_eq!(parse_target("devbox", ""), Ok(target("devbox", "~")));
        assert_eq!(
            parse_target(" me@10.0.0.2 ", " /srv/app "),
            Ok(target("me@10.0.0.2", "/srv/app"))
        );
        assert_eq!(
            parse_target("devbox", "code/app"),
            Ok(target("devbox", "code/app"))
        );
    }

    #[test]
    fn reads_paths_typed_into_the_host_field() {
        assert_eq!(
            parse_target("devbox:/srv/app", ""),
            Ok(target("devbox", "/srv/app"))
        );
        assert_eq!(
            parse_target("me@devbox:~/app", ""),
            Ok(target("me@devbox", "~/app"))
        );
        assert_eq!(
            parse_target("ssh://devbox/srv/app", ""),
            Ok(target("devbox", "/srv/app"))
        );
        assert_eq!(parse_target("ssh://devbox", ""), Ok(target("devbox", "~")));
        assert_eq!(parse_target("ssh://devbox/", ""), Ok(target("devbox", "~")));
        // The Folder field wins over a path in the Host field.
        assert_eq!(
            parse_target("devbox:/srv/app", "/tmp"),
            Ok(target("devbox", "/tmp"))
        );
    }

    #[test]
    fn rejects_unusable_fields() {
        assert_eq!(parse_target("  ", ""), Err(TargetError::MissingHost));
        assert_eq!(
            parse_target("-oProxyCommand=x", ""),
            Err(TargetError::InvalidHost)
        );
        assert_eq!(parse_target("dev box", ""), Err(TargetError::InvalidHost));
        assert_eq!(
            parse_target("devbox", "a\nb"),
            Err(TargetError::InvalidFolder)
        );
    }

    #[test]
    fn fills_the_fields_from_a_remote_root() {
        let root = creso_ssh::encode("devbox", "/srv/app");
        assert_eq!(
            fields_for_root(&root),
            Some(("devbox".to_owned(), "/srv/app".to_owned()))
        );
        assert_eq!(fields_for_root(Path::new("/srv/app")), None);
    }

    #[test]
    fn suggests_matching_hosts_prefix_first() {
        let aliases: Vec<String> = ["prod-db", "dev", "devbox", "my-dev", "Staging"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(suggestions(&aliases, "dev"), vec!["devbox", "my-dev"]);
        assert_eq!(suggestions(&aliases, "STAG"), vec!["Staging"]);
        assert_eq!(suggestions(&aliases, "").len(), aliases.len());
        let many: Vec<String> = (0..20).map(|n| format!("host{n}")).collect();
        assert_eq!(suggestions(&many, "host").len(), MAX_SUGGESTIONS);
    }
}
