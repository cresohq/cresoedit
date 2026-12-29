//! Decides which agent turn made a recorded change.
//!
//! Every file-edit tool call announces its files when it starts and again when it finishes, so
//! each turn has a claim span per file. A change at time `t` belongs to the single turn whose span
//! for that file contains `t`. When no span contains it exactly, spans widened by [`GRACE_MS`]
//! (event delivery latency, providers that only report finished edits) are used. When several
//! concurrent turns still qualify, the change is shared and is never undone for just one of them.

use std::collections::BTreeMap;

use crate::model::{ClaimSpan, Owner, TurnInfo, TurnRef, Version, VersionSource};

/// Tolerance for watcher latency and tool-call updates that arrive after the write.
pub(crate) const GRACE_MS: u64 = 1_500;

fn in_turn(turn: &TurnInfo, at_ms: u64) -> bool {
    at_ms.saturating_add(GRACE_MS) >= turn.started_ms
        && turn
            .ended_ms
            .is_none_or(|end| at_ms <= end.saturating_add(GRACE_MS))
}

const fn contains(span: ClaimSpan, at_ms: u64, grace: u64) -> bool {
    span.first_ms.saturating_sub(grace) <= at_ms && at_ms <= span.last_ms.saturating_add(grace)
}

fn matching<'a>(
    path: &str,
    at_ms: u64,
    grace: u64,
    turns: &'a BTreeMap<TurnRef, TurnInfo>,
) -> Vec<&'a TurnRef> {
    turns
        .iter()
        .filter(|(_, info)| {
            in_turn(info, at_ms)
                && info
                    .paths
                    .get(path)
                    .is_some_and(|span| contains(*span, at_ms, grace))
        })
        .map(|(turn, _)| turn)
        .collect()
}

pub(crate) fn owner(path: &str, version: &Version, turns: &BTreeMap<TurnRef, TurnInfo>) -> Owner {
    if version.source != VersionSource::Disk {
        return Owner::Unknown;
    }
    let strict = matching(path, version.at_ms, 0, turns);
    let candidates = if strict.is_empty() {
        matching(path, version.at_ms, GRACE_MS, turns)
    } else {
        strict
    };
    match candidates.as_slice() {
        [] => Owner::Unknown,
        [single] => Owner::Turn((*single).clone()),
        several => Owner::Shared(several.iter().map(|turn| (*turn).clone()).collect()),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::{GRACE_MS, owner};
    use crate::model::{ClaimSpan, Owner, TurnInfo, TurnRef, Version, VersionSource};

    fn turn(chat: &str, span: (u64, u64), end: Option<u64>, paths: &[&str]) -> (TurnRef, TurnInfo) {
        (
            TurnRef {
                chat_id: chat.into(),
                prompt_id: 1,
            },
            TurnInfo {
                label: chat.into(),
                started_ms: span.0,
                ended_ms: end,
                paths: paths
                    .iter()
                    .map(|p| {
                        let span = ClaimSpan {
                            first_ms: span.0,
                            last_ms: span.1,
                        };
                        ((*p).to_owned(), span)
                    })
                    .collect(),
                missed: BTreeSet::new(),
            },
        )
    }

    fn at(at_ms: u64) -> Version {
        version(at_ms, VersionSource::Disk)
    }

    fn version(at_ms: u64, source: VersionSource) -> Version {
        Version {
            id: 1,
            at_ms,
            blob: None,
            source,
            continuous: true,
        }
    }

    #[test]
    fn attributes_changes_to_the_single_claiming_turn() {
        let turns = BTreeMap::from([
            turn("a", (100, 200), None, &["x.rs"]),
            turn("b", (100, 200), None, &["y.rs"]),
        ]);
        assert!(matches!(owner("x.rs", &at(150), &turns), Owner::Turn(t) if t.chat_id == "a"));
        assert!(matches!(owner("y.rs", &at(150), &turns), Owner::Turn(t) if t.chat_id == "b"));
        assert_eq!(owner("z.rs", &at(150), &turns), Owner::Unknown);
        assert_eq!(
            owner("x.rs", &version(150, VersionSource::Revert), &turns),
            Owner::Unknown
        );
    }

    #[test]
    fn uses_the_grace_period_only_when_no_span_matches_exactly() {
        let turns = BTreeMap::from([turn("a", (10_000, 10_000), None, &["x.rs"])]);
        assert!(matches!(
            owner("x.rs", &at(10_000 - GRACE_MS), &turns),
            Owner::Turn(_)
        ));
        assert_eq!(
            owner("x.rs", &at(10_001 + GRACE_MS), &turns),
            Owner::Unknown
        );
        let ended = BTreeMap::from([turn("a", (100, 5_000), Some(5_000), &["x.rs"])]);
        assert_eq!(owner("x.rs", &at(5_001 + GRACE_MS), &ended), Owner::Unknown);
    }

    #[test]
    fn interleaved_agents_on_one_file_stay_separate_unless_truly_simultaneous() {
        let turns = BTreeMap::from([
            turn("a", (1_000, 1_120), None, &["x.rs"]),
            turn("b", (1_150, 1_220), None, &["x.rs"]),
        ]);
        assert!(matches!(owner("x.rs", &at(1_100), &turns), Owner::Turn(t) if t.chat_id == "a"));
        assert!(matches!(owner("x.rs", &at(1_200), &turns), Owner::Turn(t) if t.chat_id == "b"));
        // Between both spans: within the grace period of both, so it is shared.
        assert!(matches!(owner("x.rs", &at(1_135), &turns), Owner::Shared(t) if t.len() == 2));
        let overlapping = BTreeMap::from([
            turn("a", (1_000, 2_000), None, &["x.rs"]),
            turn("b", (1_500, 2_500), None, &["x.rs"]),
        ]);
        assert!(matches!(
            owner("x.rs", &at(1_700), &overlapping),
            Owner::Shared(_)
        ));
    }
}
