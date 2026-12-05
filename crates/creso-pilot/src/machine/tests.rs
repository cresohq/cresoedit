use proptest::prelude::*;

use super::{PilotAction as A, PilotEvent as E, PilotState as S, RunPhase, transition};

fn run(events: &[E]) -> (S, Vec<A>) {
    let mut state = S::Idle;
    let mut actions = Vec::new();
    for event in events {
        let (next, mut emitted) = transition(state, *event);
        state = next;
        actions.append(&mut emitted);
    }
    (state, actions)
}

#[test]
fn happy_path_runs_one_issue_and_picks_again() {
    let (state, actions) = run(&[
        E::Play,
        E::QueueLoaded(Some(7)),
        E::Prepared,
        E::AgentStarted(0),
        E::AgentFinished,
        E::Finished,
    ]);
    assert_eq!(state, S::Picking);
    assert_eq!(
        actions,
        [
            A::LoadQueue,
            A::PrepareIssue(7),
            A::StartAgent { issue: 7, from: 0 },
            A::FinishIssue(7),
            A::LoadQueue,
        ]
    );
}

#[test]
fn provider_fallback_then_waiting_then_retry() {
    let (state, actions) = run(&[
        E::Play,
        E::QueueLoaded(Some(3)),
        E::Prepared,
        E::AgentStarted(0),
        E::ProviderFailed,
        E::AgentStarted(1),
        E::ProviderFailed,
        E::NoProviderAvailable,
    ]);
    assert_eq!(state, S::Waiting { issue: 3 });
    assert!(actions.contains(&A::StartAgent { issue: 3, from: 2 }));
    assert!(actions.ends_with(&[A::ScheduleRetry, A::NotifyNoProvider]));
    let (state, actions) = transition(state, E::RetryDue);
    assert_eq!(actions, [A::StartAgent { issue: 3, from: 0 }]);
    assert!(matches!(
        state,
        S::Working {
            phase: RunPhase::Working,
            provider: 0,
            ..
        }
    ));
}

#[test]
fn pause_finishes_the_current_issue_first() {
    let (state, _) = run(&[E::Play, E::QueueLoaded(Some(1)), E::Prepared, E::Pause]);
    assert_eq!(state.label(), "Pausing after this issue");
    let (state, actions) = run(&[
        E::Play,
        E::QueueLoaded(Some(1)),
        E::Prepared,
        E::Pause,
        E::AgentFinished,
        E::Finished,
    ]);
    assert_eq!(state, S::Paused);
    assert_eq!(actions.last(), Some(&A::FinishIssue(1)));
}

#[test]
fn stop_waits_for_background_steps() {
    // During preparation: nothing is aborted until the worktree exists.
    let (state, actions) = run(&[E::Play, E::QueueLoaded(Some(5)), E::Stop]);
    assert!(matches!(state, S::Stopping { issue: 5, .. }));
    assert!(!actions.contains(&A::AbortIssue(5)));
    let (state, actions) = transition(state, E::Prepared);
    assert_eq!(actions, [A::AbortIssue(5)]);
    assert_eq!(transition(state, E::Finished).0, S::Idle);
    // During finishing: the result is recorded, nothing is undone.
    let (state, actions) = run(&[
        E::Play,
        E::QueueLoaded(Some(5)),
        E::Prepared,
        E::AgentFinished,
        E::Stop,
    ]);
    assert!(!actions.contains(&A::AbortIssue(5)));
    assert_eq!(transition(state, E::Play).0, state);
    assert_eq!(transition(state, E::Finished).0, S::Idle);
    // While the agent works: it is cancelled right away.
    let (_, actions) = run(&[E::Play, E::QueueLoaded(Some(5)), E::Prepared, E::Stop]);
    assert_eq!(actions.last(), Some(&A::AbortIssue(5)));
}

#[test]
fn empty_queue_stops_and_notifies() {
    assert_eq!(
        run(&[E::Play, E::QueueLoaded(None)]),
        (S::Idle, vec![A::LoadQueue, A::NotifyQueueEmpty])
    );
}

#[test]
fn failed_preparation_still_finishes_the_issue() {
    let (state, actions) = run(&[
        E::Play,
        E::QueueLoaded(Some(2)),
        E::PrepareFailed,
        E::Finished,
    ]);
    assert_eq!(state, S::Picking);
    assert!(actions.contains(&A::FailIssue(2)));
}

fn any_event() -> impl Strategy<Value = E> {
    prop_oneof![
        Just(E::Play),
        Just(E::Pause),
        Just(E::Stop),
        (0u64..4).prop_map(|n| E::QueueLoaded(Some(n))),
        Just(E::QueueLoaded(None)),
        Just(E::QueueFailed),
        Just(E::Prepared),
        Just(E::PrepareFailed),
        (0usize..4).prop_map(E::AgentStarted),
        Just(E::NoProviderAvailable),
        Just(E::ProviderFailed),
        Just(E::AgentFinished),
        Just(E::Finished),
        Just(E::RetryDue),
    ]
}

proptest! {
    /// An issue is only dropped through `AbortIssue` or a recorded `Finished`, and at most one
    /// retry timer exists at any time.
    #[test]
    fn issues_are_never_lost_and_timers_never_leak(events in proptest::collection::vec(any_event(), 0..60)) {
        let mut state = S::Idle;
        let mut timer = false;
        for event in events {
            let (next, actions) = transition(state, event);
            if let Some(issue) = state.issue() && next.issue() != Some(issue) {
                prop_assert!(
                    actions.contains(&A::AbortIssue(issue)) || event == E::Finished
                        || (matches!(state, S::Waiting { .. }) && matches!(next, S::Working { .. })),
                    "issue {issue} dropped by {event:?} from {state:?}"
                );
            }
            for action in &actions {
                match action {
                    A::ScheduleRetry => { prop_assert!(!timer); timer = true; }
                    A::CancelRetry => { prop_assert!(timer); timer = false; }
                    _ => {}
                }
            }
            if matches!(state, S::Waiting { .. }) && event == E::RetryDue {
                timer = false;
            }
            prop_assert_eq!(timer, matches!(next, S::Waiting { .. }));
            state = next;
        }
    }

    /// Stop rests in `Idle` once the in-flight step reports back (`Prepared`/`Finished`).
    #[test]
    fn stop_always_ends_in_idle(events in proptest::collection::vec(any_event(), 0..30)) {
        let (state, _) = run(&events);
        let (mut state, _) = transition(state, E::Stop);
        for event in [E::Prepared, E::Finished] {
            state = transition(state, event).0;
        }
        prop_assert_eq!(state, S::Idle);
    }
}
