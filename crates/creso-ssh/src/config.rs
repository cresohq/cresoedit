//! Host aliases from the user's OpenSSH configuration, offered in the Connect to SSH Host
//! dialog. Only names are read; `ssh` itself applies every option when it connects.

use std::path::{Path, PathBuf};

/// How deep `Include` directives are followed.
const MAX_INCLUDE_DEPTH: usize = 8;

/// The user's `~/.ssh/config`, if a home folder is known.
///
/// [`crate::CONFIG_ENV`] replaces it when set.
pub fn default_config_path() -> Option<PathBuf> {
    if let Some(config) = std::env::var_os(crate::control::CONFIG_ENV) {
        return Some(PathBuf::from(config));
    }
    dirs::home_dir().map(|home| home.join(".ssh").join("config"))
}

/// Reads the concrete host aliases (no wildcard patterns) of `config` and the files it
/// includes, in file order and without duplicates. A missing file yields no hosts.
///
/// Blocking file I/O: call it off the UI thread.
pub fn read_host_aliases(config: &Path) -> Vec<String> {
    let base = config.parent().map_or_else(PathBuf::new, Path::to_path_buf);
    let mut hosts = Vec::new();
    collect(config, &base, 0, &mut hosts);
    hosts
}

fn collect(file: &Path, base: &Path, depth: usize, hosts: &mut Vec<String>) {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(err) => {
            if err.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(file = %file.display(), %err, "Could not read SSH hosts");
            }
            return;
        }
    };
    for directive in parse_directives(&text) {
        match directive {
            Directive::Host(names) => {
                for name in names {
                    if !hosts.contains(&name) {
                        hosts.push(name);
                    }
                }
            }
            Directive::Include(patterns) if depth < MAX_INCLUDE_DEPTH => {
                for pattern in patterns {
                    for path in expand_include(&pattern, base) {
                        collect(&path, base, depth + 1, hosts);
                    }
                }
            }
            Directive::Include(_) => {}
        }
    }
}

/// A directive of an OpenSSH client configuration that names hosts or other files.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Directive {
    /// `Host a b c`: the concrete names, without patterns and negations.
    Host(Vec<String>),
    /// `Include path…`.
    Include(Vec<String>),
}

fn parse_directives(text: &str) -> Vec<Directive> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let (keyword, rest) = split_keyword(line)?;
            let words = split_words(rest);
            if keyword.eq_ignore_ascii_case("host") {
                let names = words
                    .into_iter()
                    .filter(|word| is_concrete_host(word))
                    .collect();
                Some(Directive::Host(names))
            } else if keyword.eq_ignore_ascii_case("include") {
                Some(Directive::Include(words))
            } else {
                None
            }
        })
        .collect()
}

/// Splits `Keyword value` and `Keyword=value`.
fn split_keyword(line: &str) -> Option<(&str, &str)> {
    let end = line.find(|c: char| c.is_whitespace() || c == '=')?;
    let (keyword, rest) = line.split_at(end);
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest).trim_start();
    Some((keyword, rest))
}

/// Splits the arguments of a directive, honoring double quotes.
fn split_words(rest: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in rest.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

fn is_concrete_host(name: &str) -> bool {
    !name.contains(['*', '?', '!']) && crate::path::is_valid_host(name)
}

/// Resolves an `Include` pattern: `~/` is the home folder, relative paths start in `~/.ssh`,
/// and a `*` in the last component matches any file name.
fn expand_include(pattern: &str, base: &Path) -> Vec<PathBuf> {
    let path = pattern.strip_prefix("~/").map_or_else(
        || base.join(pattern),
        |rest| dirs::home_dir().unwrap_or_default().join(rest),
    );
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return Vec::new();
    };
    if !name.contains('*') {
        return vec![path];
    }
    let Some(dir) = path.parent() else {
        return Vec::new();
    };
    let Some((prefix, suffix)) = name.split_once('*') else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut matches: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|candidate| {
            candidate
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| {
                    n.len() >= prefix.len() + suffix.len()
                        && n.starts_with(prefix)
                        && n.ends_with(suffix)
                })
        })
        .collect();
    matches.sort();
    matches
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn parses_host_directives() {
        let directives = parse_directives(
            "# comment\nHost devbox prod-*  !bad \"quoted name\"\n  HostName 1.2.3.4\nhost=other\nInclude conf.d/*\n",
        );
        assert_eq!(
            directives,
            [
                Directive::Host(vec!["devbox".into()]),
                Directive::Host(vec!["other".into()]),
                Directive::Include(vec!["conf.d/*".into()]),
            ]
        );
    }

    #[test]
    fn reads_aliases_with_includes() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        std::fs::create_dir(dir.path().join("conf.d"))?;
        std::fs::write(
            dir.path().join("config"),
            "Include conf.d/*.conf\nHost devbox\nHost *\n  User me\n",
        )?;
        std::fs::write(dir.path().join("conf.d/a.conf"), "Host build-1 devbox\n")?;
        std::fs::write(dir.path().join("conf.d/b.txt"), "Host skipped\n")?;
        let hosts = read_host_aliases(&dir.path().join("config"));
        assert_eq!(hosts, ["build-1", "devbox"]);
        assert_eq!(read_host_aliases(&dir.path().join("missing")).len(), 0);
        Ok(())
    }
}
