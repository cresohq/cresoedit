//! Debug builds on Windows: an offline rehearsal of a setup update in an isolated profile.
//!
//! Only together with `CRESO_DEBUG_PROFILE` (the isolated profile of a debug build), three
//! variables point the updater at local fixtures:
//!
//! - `CRESO_DEBUG_UPDATE_FEED`: a loopback `http://` address that answers like GitHub's
//!   latest-release API, with asset links on the same machine.
//! - `CRESO_DEBUG_UPDATE_KEY`: a throwaway minisign public key (the base64 line of its `.pub`).
//! - `CRESO_DEBUG_SETUP_SANDBOX`: the setup program's `--sandbox` folder. The install in its
//!   `LocalAppData\Programs\CresoEdit` counts as the setup install, and the setup program gets
//!   `--sandbox`, so it writes a registry file there instead of the user's registry.
//!
//! Release builds compile none of this: [`current`] is always empty there.

use std::ffi::OsString;
use std::path::PathBuf;

/// The rehearsal settings of this process; all empty outside a Windows debug build.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Rehearsal {
    /// The local release feed.
    pub(crate) feed: Option<String>,
    /// The throwaway public key.
    pub(crate) key: Option<String>,
    /// The setup program's sandbox folder.
    pub(crate) sandbox: Option<PathBuf>,
}

/// The values of the rehearsal variables, as read from the environment.
#[derive(Debug, Default)]
pub(crate) struct Vars {
    pub(crate) profile: Option<OsString>,
    pub(crate) feed: Option<OsString>,
    pub(crate) key: Option<OsString>,
    pub(crate) sandbox: Option<OsString>,
}

impl Rehearsal {
    /// Reads the variables. Without an absolute isolated profile nothing counts, a feed must be
    /// a loopback `http://` address, and the sandbox an absolute folder.
    #[cfg_attr(
        not(any(test, all(windows, debug_assertions))),
        expect(dead_code, reason = "used by Windows debug builds and tests only")
    )]
    pub(crate) fn parse(vars: Vars) -> Self {
        let absolute = |value: OsString| Some(PathBuf::from(value)).filter(|p| p.is_absolute());
        if vars.profile.and_then(absolute).is_none() {
            return Self::default();
        }
        let text = |value: OsString| {
            value
                .into_string()
                .ok()
                .map(|text| text.trim().to_owned())
                .filter(|text| !text.is_empty())
        };
        Self {
            feed: vars.feed.and_then(text).filter(|url| is_loopback(url)),
            key: vars.key.and_then(text),
            sandbox: vars.sandbox.and_then(absolute),
        }
    }
}

/// Whether `url` is a plain `http://` address on this machine.
pub(crate) fn is_loopback(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or_default();
    ["127.0.0.1:", "localhost:", "[::1]:"].iter().any(|host| {
        authority
            .strip_prefix(host)
            .is_some_and(|port| port.parse::<u16>().is_ok())
    })
}

/// The rehearsal settings of this process.
#[cfg(all(windows, debug_assertions))]
pub(crate) fn current() -> Rehearsal {
    let var = std::env::var_os;
    Rehearsal::parse(Vars {
        profile: var("CRESO_DEBUG_PROFILE"),
        feed: var("CRESO_DEBUG_UPDATE_FEED"),
        key: var("CRESO_DEBUG_UPDATE_KEY"),
        sandbox: var("CRESO_DEBUG_SETUP_SANDBOX"),
    })
}

/// The rehearsal settings of this process: never any outside a Windows debug build.
#[cfg(not(all(windows, debug_assertions)))]
pub(crate) fn current() -> Rehearsal {
    Rehearsal::default()
}

#[cfg(test)]
mod tests;
