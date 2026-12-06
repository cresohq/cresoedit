//! The line under an agent CLI account that says how it is signed in.

use creso_agents::AccountProfile;

/// Shown when the account has no hint of its own: the CLI then uses the sign-in it keeps itself,
/// in the Keychain on macOS and in its own files elsewhere.
const SYSTEM_SIGN_IN_HINT: &str = if cfg!(target_os = "macos") {
    "Uses macOS Keychain sign-in"
} else {
    "Uses the sign-in saved by the CLI"
};

/// The hint of `profile`, or the platform's default wording.
pub(super) fn account_hint(profile: Option<&AccountProfile>) -> &str {
    profile
        .and_then(|profile| profile.account_hint.as_deref())
        .unwrap_or(SYSTEM_SIGN_IN_HINT)
}

#[cfg(test)]
mod tests {
    use super::{SYSTEM_SIGN_IN_HINT, account_hint};

    #[test]
    fn the_default_names_the_keychain_only_on_macos() {
        assert_eq!(account_hint(None), SYSTEM_SIGN_IN_HINT);
        assert_eq!(
            SYSTEM_SIGN_IN_HINT.contains("Keychain"),
            cfg!(target_os = "macos")
        );
    }
}
