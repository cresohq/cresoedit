use std::collections::BTreeSet;

use proptest::prelude::*;

use super::super::{
    FleetAction as A, FleetEvent as E, FleetMode as M, FleetState, MAX_PARALLEL, RunStep as S,
    StopWait,
};
use super::NONE;

fn any_event() -> impl Strategy<Value = E> {
    let issue = 1u64..7;
    prop_oneof![
        Just(E::Play),
        Just(E::Pause),
        Just(E::Stop),
        issue.clone().prop_map(E::StopIssue),
        (0u8..6).prop_map(E::SetMaxParallel),
        proptest::collection::vec(issue.clone(), 0..5).prop_map(E::QueueLoaded),
        Just(E::QueueFailed),
        issue.clone().prop_map(E::Prepared),
        issue.clone().prop_map(E::PrepareFailed),
        (issue.clone(), 0usize..3).prop_map(|(n, p)| E::AgentStarted(n, p)),
        issue.clone().prop_map(E::NoProviderAvailable),
        issue.clone().prop_map(E::ProviderFailed),
        issue.clone().prop_map(E::AgentFinished),
        issue.clone().prop_map(E::Finished),
        issue.clone().prop_map(E::MergeConflict),
        issue.prop_map(E::RetryDue),
    ]
}

const fn holds_lock(step: S) -> bool {
    matches!(step, S::Finishing | S::Stopping(StopWait::Finish))
}

/// Tracks what the runner would see, to check the coordinator's promises.
#[derive(Default)]
struct Runner {
    /// Issues with a scheduled retry.
    timers: BTreeSet<u64>,
    /// Issues for which a finishing, failing, or abort step was requested.
    ending: BTreeSet<u64>,
}

impl Runner {
    fn check(
        &mut self,
        before: &FleetState,
        event: &E,
        actions: &[A],
        after: &FleetState,
    ) -> Result<(), TestCaseError> {
        if let E::RetryDue(issue) = event
            && before.run(*issue).is_some_and(|run| run.step == S::Waiting)
        {
            self.timers.remove(issue);
        }
        for action in actions {
            match *action {
                A::PrepareIssue { issue, slot } => {
                    prop_assert!(before.run(issue).is_none(), "#{issue} started twice");
                    prop_assert!((1..=MAX_PARALLEL).contains(&slot));
                    prop_assert!(after.runs().len() <= usize::from(after.max_parallel()));
                    self.ending.remove(&issue);
                }
                A::ScheduleRetry(issue) => prop_assert!(self.timers.insert(issue)),
                A::CancelRetry(issue) => prop_assert!(self.timers.remove(&issue)),
                A::FinishIssue(issue) | A::FailIssue(issue) | A::AbortIssue(issue) => {
                    self.ending.insert(issue);
                }
                _ => {}
            }
        }
        // A run only ends through `Finished` after the runner was asked to end it.
        for issue in before.runs().keys() {
            if after.run(*issue).is_none() {
                prop_assert_eq!(event, &E::Finished(*issue));
                prop_assert!(self.ending.contains(issue), "#{} lost", issue);
            }
        }
        let waiting: BTreeSet<u64> = after
            .runs()
            .iter()
            .filter(|(_, run)| run.step == S::Waiting)
            .map(|(issue, _)| *issue)
            .collect();
        prop_assert_eq!(&self.timers, &waiting, "timers leak");
        let slots: BTreeSet<u8> = after.runs().values().map(|run| run.slot).collect();
        prop_assert_eq!(slots.len(), after.runs().len(), "slots shared");
        let finishing = after
            .runs()
            .values()
            .filter(|run| holds_lock(run.step))
            .count();
        prop_assert!(finishing <= 1, "two runs finish at once");
        if after.mode() == M::Idle {
            prop_assert!(after.runs().is_empty());
        }
        Ok(())
    }
}

proptest! {
    /// Issues never run twice, never exceed the limit when they start, never get lost, share no
    /// slot, never finish at the same time, and leak no retry timer.
    #[test]
    fn the_coordinator_keeps_its_promises(
        max in 1u8..=MAX_PARALLEL,
        events in proptest::collection::vec(any_event(), 0..80),
    ) {
        let mut state = FleetState::new(max);
        let mut runner = Runner::default();
        for event in events {
            let before = state.clone();
            let actions = state.apply(event.clone());
            runner.check(&before, &event, &actions, &state)?;
        }
    }

    /// Stop rests in `Idle` once every in-flight step reports back.
    #[test]
    fn stop_always_ends_in_idle(
        max in 1u8..=MAX_PARALLEL,
        events in proptest::collection::vec(any_event(), 0..60),
    ) {
        let mut state = FleetState::new(max);
        for event in events {
            state.apply(event);
        }
        state.apply(E::Stop);
        let issues: Vec<u64> = state.runs().keys().copied().collect();
        for issue in issues {
            state.apply(E::Prepared(issue));
            state.apply(E::Finished(issue));
        }
        prop_assert_eq!(state.mode(), M::Idle);
        prop_assert!(state.runs().is_empty());
        prop_assert_eq!(state.apply(E::Prepared(1)), NONE);
    }
}
