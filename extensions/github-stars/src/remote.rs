//! Finding the GitHub repository of a project from its Git remotes.

use std::fmt;

/// A repository on github.com.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct GithubRepo {
    /// Account or organization.
    pub(crate) owner: String,
    /// Repository name without `.git`.
    pub(crate) name: String,
}

impl GithubRepo {
    /// The repository's page on GitHub.
    pub(crate) fn url(&self) -> String {
        format!("https://github.com/{self}")
    }
}

impl fmt::Display for GithubRepo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

/// Hosts that serve github.com repositories (`ssh.github.com` is SSH over port 443).
const GITHUB_HOSTS: [&str; 3] = ["github.com", "www.github.com", "ssh.github.com"];

/// Parses a github.com remote URL; other hosts give `None`.
///
/// Accepts every form Git does: HTTPS (`https://github.com/o/r`), scp-like SSH (`git@github.com:o/r.git`), and `ssh://` or `git://` URLs, with an optional user,
/// port, `.git` suffix, and trailing slash.
pub(crate) fn parse_remote_url(url: &str) -> Option<GithubRepo> {
    let url = url.trim();
    let (host, path) = if let Some((scheme, rest)) = url.split_once("://") {
        if !matches!(
            scheme.to_ascii_lowercase().as_str(),
            "https" | "http" | "ssh" | "git" | "git+ssh" | "ssh+git"
        ) {
            return None;
        }
        let (authority, path) = rest.split_once('/')?;
        let host = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host);
        let host = host.split_once(':').map_or(host, |(host, _)| host);
        (host, path)
    } else {
        // scp-like syntax: `[user@]host:owner/repo`. A path before the colon is a local path.
        let (authority, path) = url.split_once(':')?;
        if authority.contains('/') {
            return None;
        }
        let host = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host);
        (host, path)
    };
    if !GITHUB_HOSTS
        .iter()
        .any(|known| host.eq_ignore_ascii_case(known))
    {
        return None;
    }
    let path = path.trim_start_matches('/').trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, name) = path.split_once('/')?;
    (valid_segment(owner) && valid_segment(name)).then(|| GithubRepo {
        owner: owner.to_owned(),
        name: name.to_owned(),
    })
}

/// Owner and repository names: letters, digits, `-`, `_`, and `.`, never `.` or `..` alone.
fn valid_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Parses `owner/name` (the value `gh repo set-default` stores for a fork's parent).
fn parse_slug(slug: &str) -> Option<GithubRepo> {
    let (owner, name) = slug.trim().split_once('/')?;
    (valid_segment(owner) && valid_segment(name)).then(|| GithubRepo {
        owner: owner.to_owned(),
        name: name.to_owned(),
    })
}

/// How `gh` ranks remotes when no default repository is set.
fn remote_rank(name: &str) -> u8 {
    match name {
        "upstream" => 3,
        "github" => 2,
        "origin" => 1,
        _ => 0,
    }
}

#[derive(Default)]
struct RemoteEntry<'a> {
    name: &'a str,
    url: Option<&'a str>,
    resolved: Option<&'a str>,
}

/// Picks the project's GitHub repository from its remotes, the way `gh` does.
///
/// `settings` is `git config --get-regexp` output (`remote.<name>.url` and
/// `remote.<name>.gh-resolved` lines). The default chosen with `gh repo set-default` wins, then the remotes named `upstream`,
/// `github`, and `origin`, then any other remote on github.com (alphabetically).
pub(crate) fn select_repository(settings: &str) -> Option<GithubRepo> {
    let mut remotes: Vec<RemoteEntry<'_>> = Vec::new();
    for line in settings.lines() {
        let Some((key, value)) = line.split_once(' ') else {
            continue;
        };
        let Some(rest) = key.strip_prefix("remote.") else {
            continue;
        };
        let Some((name, variable)) = rest.rsplit_once('.') else {
            continue;
        };
        let index = remotes
            .iter()
            .position(|remote| remote.name == name)
            .unwrap_or_else(|| {
                remotes.push(RemoteEntry {
                    name,
                    ..RemoteEntry::default()
                });
                remotes.len() - 1
            });
        let Some(entry) = remotes.get_mut(index) else {
            continue;
        };
        match variable {
            // The first URL is the one Git fetches from.
            "url" if entry.url.is_none() => entry.url = Some(value),
            "gh-resolved" => entry.resolved = Some(value),
            _ => {}
        }
    }
    let chosen_default = remotes.iter().find_map(|remote| {
        let resolved = remote.resolved?.trim();
        if resolved == "base" {
            remote.url.and_then(parse_remote_url)
        } else {
            parse_slug(resolved)
        }
    });
    if chosen_default.is_some() {
        return chosen_default;
    }
    remotes
        .iter()
        .filter_map(|remote| Some((remote, parse_remote_url(remote.url?)?)))
        .max_by(|(a, _), (b, _)| {
            remote_rank(a.name)
                .cmp(&remote_rank(b.name))
                .then_with(|| b.name.cmp(a.name))
        })
        .map(|(_, repo)| repo)
}

#[cfg(test)]
mod tests;
