//! The computer's name shown in the Remote Companion, so users with several machines can tell
//! them apart.

/// Shown when the system has no usable name.
const FALLBACK: &str = "CresoEdit";
/// macOS adds the Bonjour domain to its host name.
const LOCAL_SUFFIX: &str = ".local";

/// The system host name (`uname`), without a trailing `.local`. The `HOSTNAME` and
/// `COMPUTERNAME` variables are only a fallback: an app started from Finder, the Dock, or a
/// desktop launcher does not have them.
#[must_use]
pub fn resolve_host_name() -> String {
    #[cfg(unix)]
    let system = rustix::system::uname();
    #[cfg(unix)]
    let system = system.nodename().to_string_lossy();
    #[cfg(windows)]
    let system = std::env::var("COMPUTERNAME").unwrap_or_default();
    clean_host_name(&system)
        .or_else(|| {
            std::env::var("HOSTNAME")
                .or_else(|_| std::env::var("COMPUTERNAME"))
                .ok()
                .and_then(|name| clean_host_name(&name))
        })
        .unwrap_or_else(|| String::from(FALLBACK))
}

/// Trims `raw` and drops a trailing `.local` (any case). `None` when nothing usable remains.
fn clean_host_name(raw: &str) -> Option<String> {
    let name = raw.trim();
    let name = match name
        .len()
        .checked_sub(LOCAL_SUFFIX.len())
        .and_then(|at| name.split_at_checked(at))
    {
        Some((head, suffix)) if suffix.eq_ignore_ascii_case(LOCAL_SUFFIX) => head.trim(),
        _ => name,
    };
    // Linux reports `(none)` when no host name was ever set.
    (!name.is_empty() && name != "(none)").then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{clean_host_name, resolve_host_name};

    #[test]
    fn host_names_are_trimmed_and_lose_local() {
        assert_eq!(
            clean_host_name("  studio.local \n").as_deref(),
            Some("studio")
        );
        assert_eq!(clean_host_name("build-box").as_deref(), Some("build-box"));
        assert_eq!(
            clean_host_name("a.local.lan").as_deref(),
            Some("a.local.lan")
        );
    }

    #[test]
    fn empty_names_are_unusable() {
        assert_eq!(clean_host_name(""), None);
        assert_eq!(clean_host_name("   "), None);
        assert_eq!(clean_host_name(".local"), None);
        assert_eq!(clean_host_name("(none)"), None);
    }

    #[test]
    fn the_system_name_is_used_without_environment_variables() {
        // The test process may lack `HOSTNAME`, like an app started from a launcher; the
        // name still comes from the system.
        let name = resolve_host_name();
        assert_ne!(name, "");
        assert_eq!(clean_host_name(&name).as_deref(), Some(name.as_str()));
    }
}
