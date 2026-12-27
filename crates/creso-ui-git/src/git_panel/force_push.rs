//! Which force push item the Git overflow menu offers, and what it runs.
//!
//! Pure logic without GPUI so the menu decision is unit-tested: the item only appears with
//! `git.allow_force_push` on, and its label always names the mode it runs.

use creso_core::GitSettings;
use creso_git::ForcePushMode;

/// The force push item of the Git overflow menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForcePushItem {
    /// Menu label naming what the item runs.
    pub label: &'static str,
    /// Force mode passed to `git push`.
    pub mode: ForcePushMode,
}

/// The force push item to show, or `None` when the menu offers no force push.
///
/// Force pushing needs an upstream and `git.allow_force_push`. With
/// `git.use_force_push_with_lease` the item runs `--force-with-lease --force-if-includes`,
/// otherwise a plain `--force`.
#[must_use]
pub fn force_push_item(settings: &GitSettings, has_upstream: bool) -> Option<ForcePushItem> {
    if !has_upstream || !settings.allow_force_push {
        return None;
    }
    Some(if settings.use_force_push_with_lease {
        ForcePushItem {
            label: tr!("git.force_push.push_force_with_lease"),
            mode: ForcePushMode::ForceWithLeaseIfIncludes,
        }
    } else {
        ForcePushItem {
            label: tr!("git.force_push.push_force"),
            mode: ForcePushMode::Force,
        }
    })
}

/// Whether pushing with `mode` asks for confirmation first: only a plain `--force`, which can
/// overwrite commits on the remote that were never fetched.
#[must_use]
pub const fn force_push_needs_confirmation(mode: ForcePushMode) -> bool {
    matches!(mode, ForcePushMode::Force)
}

#[cfg(test)]
mod tests;
