//! Where a community extension in the catalog was built from.

use serde::Deserialize;

use super::AddonError;

/// IDs under this prefix are CresoEdit's own extensions, built from its repository.
const RESERVED_PREFIX: &str = "creso.";
const GITHUB: &str = "https://github.com/";
const MAX_AUTHOR: usize = 100;

/// The reviewed source of a community extension: the repository and pinned commit its packages
/// were built from, and the author shown in the Extensions list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CatalogSource {
    /// `https://github.com/<owner>/<repository>`.
    pub repository: String,
    /// Full commit SHA the packages were built from.
    pub commit: String,
    /// Display name of the author.
    pub author: String,
}

impl CatalogSource {
    /// Browser link to the source tree at the pinned commit.
    #[must_use]
    pub fn url(&self) -> String {
        let repository = self.repository.as_str();
        let repository = repository.strip_suffix(".git").unwrap_or(repository);
        format!("{repository}/tree/{}", self.commit)
    }

    fn validate(&self) -> Result<(), AddonError> {
        let valid_repository = self
            .repository
            .strip_prefix(GITHUB)
            .and_then(|path| path.split_once('/'))
            .is_some_and(|(owner, name)| valid_segment(owner) && valid_segment(name));
        let valid_commit = self.commit.len() == 40
            && self
                .commit
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        let author = self.author.trim();
        let valid_author = !author.is_empty()
            && self.author.chars().count() <= MAX_AUTHOR
            && !self.author.chars().any(char::is_control);
        if valid_repository && valid_commit && valid_author {
            Ok(())
        } else {
            Err(AddonError::Invalid("invalid extension source"))
        }
    }
}

fn valid_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment.len() <= 100
        && !segment.starts_with('.')
        && segment
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

/// Whether `id` belongs to a third-party (community) extension rather than CresoEdit's own.
#[must_use]
pub fn is_community_id(id: &str) -> bool {
    !id.starts_with(RESERVED_PREFIX)
}

/// Checks the optional `source` of a catalog entry for `id`. Community entries record where
/// they were built from; CresoEdit's own `creso.*` entries carry none.
pub(super) fn validate(id: &str, source: Option<&CatalogSource>) -> Result<(), AddonError> {
    match source {
        Some(_) if !is_community_id(id) => Err(AddonError::Invalid(
            "the creso.* prefix is reserved for CresoEdit's own extensions",
        )),
        Some(source) => source.validate(),
        None => Ok(()),
    }
}
