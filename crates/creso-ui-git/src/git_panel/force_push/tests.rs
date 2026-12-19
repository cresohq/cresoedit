use creso_core::GitSettings;
use creso_git::ForcePushMode;

use super::{ForcePushItem, force_push_item, force_push_needs_confirmation};

fn settings(allow: bool, lease: bool) -> GitSettings {
    GitSettings {
        allow_force_push: allow,
        use_force_push_with_lease: lease,
        ..GitSettings::default()
    }
}

#[test]
fn default_settings_offer_no_force_push() {
    // Regression for #329: the item used to appear whatever `allow_force_push` said.
    assert_eq!(force_push_item(&GitSettings::default(), true), None);
}

#[test]
fn disallowed_force_push_hides_the_item_in_both_modes() {
    assert_eq!(force_push_item(&settings(false, true), true), None);
    assert_eq!(force_push_item(&settings(false, false), true), None);
}

#[test]
fn without_upstream_there_is_no_force_push() {
    assert_eq!(force_push_item(&settings(true, true), false), None);
    assert_eq!(force_push_item(&settings(true, false), false), None);
}

#[test]
fn lease_mode_is_labelled_force_with_lease() {
    assert_eq!(
        force_push_item(&settings(true, true), true),
        Some(ForcePushItem {
            label: "Push (Force with Lease)",
            mode: ForcePushMode::ForceWithLeaseIfIncludes,
        })
    );
}

#[test]
fn plain_force_is_not_labelled_with_lease() {
    // Regression for #329: a plain `--force` ran under the "Force with Lease" label.
    assert_eq!(
        force_push_item(&settings(true, false), true),
        Some(ForcePushItem {
            label: "Push (Force)",
            mode: ForcePushMode::Force,
        })
    );
}

#[test]
fn only_plain_force_needs_confirmation() {
    assert!(force_push_needs_confirmation(ForcePushMode::Force));
    assert!(!force_push_needs_confirmation(
        ForcePushMode::ForceWithLease
    ));
    assert!(!force_push_needs_confirmation(
        ForcePushMode::ForceWithLeaseIfIncludes
    ));
    assert!(!force_push_needs_confirmation(ForcePushMode::None));
}
