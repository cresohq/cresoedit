//! The first message in each direction: who is there, and whether the two understand each other.

use std::cmp::Ordering;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tracing::warn;

/// Version of the messages. Raise it only when older programs would misunderstand something;
/// additions they can ignore do not need it.
// Version 2 adds terminal clients and a project approval change that version 1 cannot read.
pub const PROTOCOL: u32 = 2;

/// What a program says about itself when it connects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Greeting {
    /// Version of the messages it speaks.
    pub protocol: u32,
    /// Release of the program, such as `4.6.0`.
    pub release: String,
    /// Names of what it can do beyond the protocol version. Unknown ones are ignored.
    #[serde(default)]
    pub can: Vec<String>,
    /// The program itself, which the manager continues as when it is newer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<PathBuf>,
}

/// How two programs fit together, seen from one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fit {
    Same,
    /// This program needs the update.
    ThisIsOlder,
    /// The other program needs the update.
    OtherIsOlder,
}

impl Greeting {
    /// The greeting of this program with the abilities `can`.
    #[must_use]
    pub fn own(can: &[&str]) -> Self {
        Self {
            protocol: PROTOCOL,
            release: String::from(env!("CARGO_PKG_VERSION")),
            can: can.iter().map(|&name| name.to_owned()).collect(),
            program: crate::program::own()
                .inspect_err(|err| warn!(%err, "The program does not know where it is"))
                .ok()
                .filter(|program| program.to_str().is_some()),
        }
    }

    /// Whether the program can do `ability`.
    #[must_use]
    pub fn can(&self, ability: &str) -> bool {
        self.can.iter().any(|name| name == ability)
    }

    /// Whether this program is newer than `other`, so that it may take over from it.
    #[must_use]
    pub fn is_newer_than(&self, other: &Self) -> bool {
        let order = self
            .protocol
            .cmp(&other.protocol)
            .then_with(|| release_numbers(&self.release).cmp(&release_numbers(&other.release)));
        order == Ordering::Greater
    }

    pub(crate) const fn fit(&self, other: &Self) -> Fit {
        if self.protocol == other.protocol {
            Fit::Same
        } else if self.protocol < other.protocol {
            Fit::ThisIsOlder
        } else {
            Fit::OtherIsOlder
        }
    }
}

/// The three numbers of a release. What is missing or not a number counts as zero.
fn release_numbers(release: &str) -> [u64; 3] {
    let numbers = release.split(['-', '+']).next().unwrap_or_default();
    let mut parts = numbers
        .split('.')
        .map(|part| part.parse().unwrap_or_default());
    [(); 3].map(|()| parts.next().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::{Fit, Greeting};

    fn greeting(protocol: u32, release: &str) -> Greeting {
        Greeting {
            protocol,
            release: release.to_owned(),
            can: Vec::new(),
            program: None,
        }
    }

    #[test]
    fn the_newer_program_is_told_apart() {
        for (newer, older) in [
            ((1, "4.10.0"), (1, "4.9.9")),
            ((1, "4.6.1"), (1, "4.6.0-beta.2+x")),
            ((2, "4.0.0"), (1, "9.0.0")),
            ((1, "5"), (1, "4.6.0")),
        ] {
            let (newer, older) = (greeting(newer.0, newer.1), greeting(older.0, older.1));
            assert!(newer.is_newer_than(&older), "{newer:?} over {older:?}");
            assert!(!older.is_newer_than(&newer), "{older:?} over {newer:?}");
        }
        let same = greeting(1, "4.6.0");
        assert!(!same.is_newer_than(&same.clone()));
    }

    #[test]
    fn both_sides_agree_on_who_needs_the_update() {
        let (old, new) = (greeting(1, "9.0.0"), greeting(2, "4.0.0"));
        assert_eq!(old.fit(&new), Fit::ThisIsOlder);
        assert_eq!(new.fit(&old), Fit::OtherIsOlder);
        assert_eq!(old.fit(&greeting(1, "1.0.0")), Fit::Same);
    }
}
