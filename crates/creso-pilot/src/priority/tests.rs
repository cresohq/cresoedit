use creso_agents::ProviderId;
use proptest::prelude::*;

use super::{ProviderPick, SharedLimits, active_runs, pick_provider, release_account};
use crate::fallback::ProviderAvailability as A;
use crate::settings::PilotProvider;

fn entry(provider: ProviderId, priority: u8) -> PilotProvider {
    PilotProvider {
        priority,
        ..PilotProvider::new(provider)
    }
}

fn pick(
    providers: &[PilotProvider],
    availability: &[A],
    active_runs: &[usize],
    tried: &[bool],
) -> Option<usize> {
    pick_provider(&ProviderPick {
        providers,
        availability,
        active_runs,
        tried,
        now: 100,
    })
}

#[test]
fn same_priority_shares_the_work_by_fewest_active_runs() {
    let list = [entry(ProviderId::Claude, 0), entry(ProviderId::Codex, 0)];
    assert_eq!(pick(&list, &[], &[], &[]), Some(0));
    assert_eq!(pick(&list, &[], &[1, 0], &[]), Some(1));
    assert_eq!(pick(&list, &[], &[1, 1], &[]), Some(0));
    assert_eq!(pick(&list, &[], &[2, 1], &[]), Some(1));
}

#[test]
fn a_higher_number_waits_until_the_lower_group_cannot_run() {
    let list = [entry(ProviderId::Codex, 1), entry(ProviderId::Claude, 0)];
    // Priority beats list order and load.
    assert_eq!(pick(&list, &[], &[0, 3], &[]), Some(1));
    // Limited (not reset yet) → the next group.
    assert_eq!(
        pick(&list, &[A::Available, A::LimitedUntil(200)], &[], &[]),
        Some(0)
    );
    // A limit that has reset counts as available again.
    assert_eq!(
        pick(&list, &[A::Available, A::LimitedUntil(50)], &[], &[]),
        Some(1)
    );
    assert_eq!(
        pick(&list, &[A::Available, A::Unavailable], &[], &[]),
        Some(0)
    );
}

#[test]
fn fallback_skips_tried_entries_and_ends_with_none() {
    let list = [entry(ProviderId::Claude, 0), entry(ProviderId::Codex, 0)];
    assert_eq!(pick(&list, &[], &[], &[true]), Some(1));
    assert_eq!(pick(&list, &[], &[], &[true, true]), None);
    assert_eq!(pick(&[], &[], &[], &[]), None);
}

#[test]
fn shared_limits_block_every_slot_until_the_reset() {
    let claude = entry(ProviderId::Claude, 0);
    let other_model = PilotProvider {
        model: Some(String::from("sonnet")),
        ..claude.clone()
    };
    let work = PilotProvider {
        profile_id: Some(String::from("work")),
        ..claude.clone()
    };
    let mut limits = SharedLimits::default();
    assert!(limits.is_empty());
    limits.mark_limited(&claude, 500, 10);
    limits.mark_limited(&claude, 300, 20);
    // The account is limited, whatever the model; another profile is not.
    assert_eq!(limits.limited_until(&other_model, 100), Some(500));
    assert!(!limits.limited_until(&work, 100).is_some());
    let providers = [work.clone(), other_model, entry(ProviderId::Codex, 1)];
    let mut availability = [A::Available, A::Available, A::Unavailable];
    limits.apply(&providers, &mut availability, 100);
    assert_eq!(
        availability,
        [A::Available, A::LimitedUntil(500), A::Unavailable]
    );
    assert!(!limits.clear_expired(499));
    assert!(limits.clear_expired(500));
    assert!(!limits.limited_until(&claude, 100).is_some());
    limits.mark_limited(&work, 900, 100);
    // A turn that began before the limit was seen does not clear it.
    assert!(!limits.clear_after_success(&work, 100));
    assert!(limits.limited_until(&work, 200).is_some());
    assert!(limits.clear_after_success(&work, 101));
    assert!(limits.is_empty());
}

#[test]
fn a_run_with_an_older_own_limit_takes_the_later_shared_reset() {
    let claude = entry(ProviderId::Claude, 0);
    let mut limits = SharedLimits::default();
    limits.mark_limited(&claude, 1200, 50);
    let providers = [claude.clone(), claude.clone(), claude];
    let mut availability = [A::LimitedUntil(1000), A::LimitedUntil(1500), A::Unavailable];
    limits.apply(&providers, &mut availability, 100);
    assert_eq!(
        availability,
        [A::LimitedUntil(1200), A::LimitedUntil(1500), A::Unavailable]
    );
}

proptest! {
    #[test]
    fn the_pick_is_usable_and_in_the_lowest_usable_group(
        entries in proptest::collection::vec((0u8..3, 0usize..3, any::<bool>(), 0u8..3), 0..8),
    ) {
        let providers: Vec<PilotProvider> = entries
            .iter()
            .map(|(priority, ..)| entry(ProviderId::Claude, *priority))
            .collect();
        let active: Vec<usize> = entries.iter().map(|(_, runs, ..)| *runs).collect();
        let tried: Vec<bool> = entries.iter().map(|(_, _, tried, _)| *tried).collect();
        let availability: Vec<A> = entries
            .iter()
            .map(|(.., state)| match state {
                0 => A::Available,
                1 => A::LimitedUntil(200),
                _ => A::Unavailable,
            })
            .collect();
        let usable: Vec<usize> = (0..providers.len())
            .filter(|i| {
                !tried.get(*i).copied().unwrap_or(true)
                    && availability.get(*i) == Some(&A::Available)
            })
            .collect();
        let chosen = pick(&providers, &availability, &active, &tried);
        match chosen {
            None => prop_assert!(usable.is_empty()),
            Some(index) => {
                prop_assert!(usable.contains(&index));
                let best = usable
                    .iter()
                    .filter_map(|i| providers.get(*i).map(|p| p.priority))
                    .min();
                prop_assert_eq!(providers.get(index).map(|p| p.priority), best);
            }
        }
    }
}

#[test]
fn counts_the_runs_of_each_entry_ignoring_priority() {
    let claude = entry(ProviderId::Claude, 0);
    let providers = [claude.clone(), entry(ProviderId::Codex, 1)];
    let running = [
        entry(ProviderId::Claude, 3),
        claude,
        entry(ProviderId::Cursor, 0),
    ];
    assert_eq!(active_runs(&providers, &running), vec![2, 0]);
    assert_eq!(active_runs(&providers, []), vec![0, 0]);
    assert_eq!(active_runs(&[], &running), Vec::<usize>::new());
}

fn on_profile(provider: ProviderId, profile_id: Option<&str>) -> PilotProvider {
    PilotProvider {
        profile_id: profile_id.map(str::to_owned),
        ..PilotProvider::new(provider)
    }
}

#[test]
fn a_lifted_limit_frees_only_that_account() {
    let work = on_profile(ProviderId::Codex, Some("work"));
    let active = on_profile(ProviderId::Codex, None);
    let claude = on_profile(ProviderId::Claude, Some("work"));
    let mut limits = SharedLimits::default();
    for entry in [&work, &active, &claude] {
        limits.mark_limited(entry, 500, 100);
    }
    assert!(
        [&work, &active, &claude]
            .iter()
            .all(|e| limits.limited_until(e, 100).is_some())
    );

    // "work" is not the active profile: only the entry naming it is freed.
    assert!(limits.clear_account(ProviderId::Codex, "work", Some("default"), false));
    assert!(!limits.limited_until(&work, 100).is_some());
    assert!(
        limits.limited_until(&active, 100).is_some()
            && limits.limited_until(&claude, 100).is_some()
    );
    assert!(!limits.clear_account(ProviderId::Codex, "work", Some("default"), false));
    // The active profile frees entries without a profile.
    assert!(limits.clear_account(ProviderId::Codex, "default", Some("default"), false));
    assert!(
        !limits.limited_until(&active, 100).is_some()
            && limits.limited_until(&claude, 100).is_some()
    );

    let providers = [work, active, claude];
    let mut availability = [
        A::LimitedUntil(500),
        A::LimitedUntil(500),
        A::LimitedUntil(500),
    ];
    assert!(release_account(
        &providers,
        &mut availability,
        ProviderId::Codex,
        "work",
        Some("work"),
    ));
    assert_eq!(
        availability,
        [A::Available, A::Available, A::LimitedUntil(500)]
    );
    let mut other = [A::Unavailable, A::Available, A::LimitedUntil(500)];
    assert!(!release_account(
        &providers,
        &mut other,
        ProviderId::Codex,
        "personal",
        Some("default"),
    ));
    assert_eq!(other, [A::Unavailable, A::Available, A::LimitedUntil(500)]);
}

#[test]
fn an_early_lift_drops_only_limits_the_quota_windows_showed() {
    let work = on_profile(ProviderId::Codex, Some("work"));
    let mut limits = SharedLimits::default();
    limits.mark_limited(&work, 500, 100);
    assert!(!limits.is_limited_in_windows(&work, 100));
    // Known only from an error message: a read without a full window says nothing.
    assert!(!limits.clear_account(ProviderId::Codex, "work", None, true));
    assert!(limits.limited_until(&work, 100).is_some());
    limits.mark_limited_in_windows(&work, 400, 120);
    assert!(limits.is_limited_in_windows(&work, 100));
    assert_eq!(limits.limited_until(&work, 100), Some(500));
    assert!(limits.clear_account(ProviderId::Codex, "work", None, true));
    assert!(!limits.limited_until(&work, 100).is_some());
}
