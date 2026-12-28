use super::{
    FleetAction as A, FleetEvent as E, FleetMode as M, FleetState, RunStep as S, StopWait,
};

mod props;

/// No actions.
const NONE: [A; 0] = [];

fn run(max: u8, events: &[E]) -> (FleetState, Vec<A>) {
    let mut state = FleetState::new(max);
    let mut actions = Vec::new();
    for event in events {
        actions.append(&mut state.apply(event.clone()));
    }
    (state, actions)
}

fn step(state: &FleetState, issue: u64) -> Option<S> {
    state.run(issue).map(|run| run.step)
}

// --- One slot: the same behavior as the single-issue machine. ---

#[test]
fn happy_path_runs_one_issue_and_picks_again() {
    let (state, actions) = run(
        1,
        &[
            E::Play,
            E::QueueLoaded(vec![7]),
            E::Prepared(7),
            E::AgentStarted(7, 0),
            E::AgentFinished(7),
            E::Finished(7),
        ],
    );
    assert_eq!(state.mode(), M::Running);
    assert!(state.is_picking());
    assert_eq!(state.label(), "Picking the next issue");
    assert_eq!(
        actions,
        [
            A::LoadQueue,
            A::PrepareIssue { issue: 7, slot: 1 },
            A::StartAgent {
                issue: 7,
                from: 0,
                conflict: false
            },
            A::FinishIssue(7),
            A::LoadQueue,
        ]
    );
}

#[test]
fn provider_fallback_then_waiting_then_retry() {
    let (mut state, actions) = run(
        1,
        &[
            E::Play,
            E::QueueLoaded(vec![3]),
            E::Prepared(3),
            E::AgentStarted(3, 0),
            E::ProviderFailed(3),
            E::AgentStarted(3, 1),
            E::ProviderFailed(3),
            E::NoProviderAvailable(3),
        ],
    );
    assert_eq!(step(&state, 3), Some(S::Waiting));
    assert_eq!(state.label(), "Waiting for a provider");
    assert!(actions.contains(&A::StartAgent {
        issue: 3,
        from: 2,
        conflict: false
    }));
    assert!(actions.ends_with(&[A::ScheduleRetry(3), A::NotifyNoProvider(3)]));
    assert_eq!(
        state.apply(E::RetryDue(3)),
        [A::StartAgent {
            issue: 3,
            from: 0,
            conflict: false
        }]
    );
    assert_eq!(step(&state, 3), Some(S::Working));
    assert_eq!(state.run(3).map(|run| run.provider), Some(0));
}

#[test]
fn play_while_waiting_retries_right_away() {
    let (mut state, _) = run(
        1,
        &[
            E::Play,
            E::QueueLoaded(vec![3]),
            E::Prepared(3),
            E::NoProviderAvailable(3),
        ],
    );
    assert_eq!(
        state.apply(E::Play),
        [
            A::CancelRetry(3),
            A::StartAgent {
                issue: 3,
                from: 0,
                conflict: false
            }
        ]
    );
}

#[test]
fn pause_finishes_the_running_issues_first() {
    let (state, _) = run(
        1,
        &[E::Play, E::QueueLoaded(vec![1]), E::Prepared(1), E::Pause],
    );
    assert_eq!(state.label(), "Pausing after the running issues");
    let (state, actions) = run(
        1,
        &[
            E::Play,
            E::QueueLoaded(vec![1]),
            E::Prepared(1),
            E::Pause,
            E::AgentFinished(1),
            E::Finished(1),
        ],
    );
    assert_eq!(state.mode(), M::Paused);
    assert_eq!(state.label(), "Paused");
    assert_eq!(actions.last(), Some(&A::FinishIssue(1)));
}

#[test]
fn pause_gives_back_runs_waiting_for_a_provider() {
    let (mut state, _) = run(
        2,
        &[
            E::Play,
            E::QueueLoaded(vec![1, 2]),
            E::Prepared(1),
            E::Prepared(2),
            E::NoProviderAvailable(1),
        ],
    );
    assert_eq!(state.apply(E::Pause), [A::CancelRetry(1), A::AbortIssue(1)]);
    assert_eq!(step(&state, 2), Some(S::Working));
    state.apply(E::Finished(1));
    assert_eq!(state.mode(), M::Paused);
    assert_eq!(state.apply(E::Finished(1)), NONE);
}

#[test]
fn stop_waits_for_background_steps() {
    // During preparation: nothing is aborted until the worktree exists.
    let (mut state, actions) = run(1, &[E::Play, E::QueueLoaded(vec![5]), E::Stop]);
    assert_eq!(state.mode(), M::Stopping);
    assert!(!actions.contains(&A::AbortIssue(5)));
    assert_eq!(state.apply(E::Prepared(5)), [A::AbortIssue(5)]);
    state.apply(E::Finished(5));
    assert_eq!(state.mode(), M::Idle);
    // During finishing: the result is recorded, nothing is undone.
    let (mut state, actions) = run(
        1,
        &[
            E::Play,
            E::QueueLoaded(vec![5]),
            E::Prepared(5),
            E::AgentFinished(5),
            E::Stop,
        ],
    );
    assert!(!actions.contains(&A::AbortIssue(5)));
    assert_eq!(state.apply(E::Play), NONE);
    state.apply(E::Finished(5));
    assert_eq!(state.mode(), M::Idle);
    // While the agent works: it is cancelled right away.
    let (_, actions) = run(
        1,
        &[E::Play, E::QueueLoaded(vec![5]), E::Prepared(5), E::Stop],
    );
    assert_eq!(actions.last(), Some(&A::AbortIssue(5)));
}

#[test]
fn empty_queue_stops_and_notifies() {
    let (state, actions) = run(1, &[E::Play, E::QueueLoaded(Vec::new())]);
    assert_eq!(state.mode(), M::Idle);
    assert_eq!(actions, [A::LoadQueue, A::NotifyQueueEmpty]);
}

#[test]
fn failed_preparation_still_finishes_the_issue() {
    let (state, actions) = run(
        1,
        &[
            E::Play,
            E::QueueLoaded(vec![2]),
            E::PrepareFailed(2),
            E::Finished(2),
        ],
    );
    assert!(state.is_picking());
    assert!(actions.contains(&A::FailIssue(2)));
    assert!(state.runs().is_empty());
}

#[test]
fn a_failed_queue_load_rests_in_idle() {
    let (state, _) = run(1, &[E::Play, E::QueueFailed]);
    assert_eq!(state.mode(), M::Idle);
    assert!(!state.is_picking());
}

// --- Several slots. ---

#[test]
fn fills_free_slots_with_the_lowest_slot_first() {
    let (mut state, actions) = run(3, &[E::Play, E::QueueLoaded(vec![5, 6, 7, 8])]);
    assert_eq!(
        actions,
        [
            A::LoadQueue,
            A::PrepareIssue { issue: 5, slot: 1 },
            A::PrepareIssue { issue: 6, slot: 2 },
            A::PrepareIssue { issue: 7, slot: 3 },
        ]
    );
    assert_eq!(state.free_slots(), 0);
    state.apply(E::PrepareFailed(6));
    assert_eq!(state.apply(E::Finished(6)), [A::LoadQueue]);
    // Issues already in flight are skipped; the freed slot 2 is reused.
    assert_eq!(
        state.apply(E::QueueLoaded(vec![5, 7, 8, 9])),
        [A::PrepareIssue { issue: 8, slot: 2 }]
    );
    assert_eq!(state.run(8).map(|run| run.slot), Some(2));
}

#[test]
fn nothing_new_while_issues_run_keeps_running() {
    let (mut state, _) = run(2, &[E::Play, E::QueueLoaded(vec![1])]);
    assert_eq!(state.mode(), M::Running);
    assert!(!state.is_picking());
    // The next finished run picks again.
    state.apply(E::PrepareFailed(1));
    // The refill scheduled for the free slot is dropped: this load replaces it.
    assert_eq!(state.apply(E::Finished(1)), [A::LoadQueue, A::CancelRefill]);
}

#[test]
fn only_one_load_is_in_flight() {
    let (mut state, actions) = run(2, &[E::Play, E::Pause, E::Play, E::Play]);
    assert_eq!(actions, [A::LoadQueue]);
    // The load started before the pause is used once it arrives.
    assert_eq!(
        state.apply(E::QueueLoaded(vec![4])),
        [A::PrepareIssue { issue: 4, slot: 1 }, A::ScheduleRefill]
    );
    // A load nobody asked for changes nothing.
    assert_eq!(state.apply(E::QueueLoaded(vec![9])), NONE);
}

#[test]
fn finishing_holds_a_lock_and_waiting_runs_finish_in_order() {
    let (mut state, _) = run(
        3,
        &[
            E::Play,
            E::QueueLoaded(vec![1, 2, 3]),
            E::Prepared(1),
            E::Prepared(2),
            E::Prepared(3),
        ],
    );
    assert_eq!(state.apply(E::AgentFinished(2)), [A::FinishIssue(2)]);
    assert_eq!(state.apply(E::AgentFinished(3)), NONE);
    assert_eq!(state.apply(E::AgentFinished(1)), NONE);
    assert_eq!(step(&state, 3), Some(S::AwaitingFinish));
    assert_eq!(
        state.apply(E::Finished(2)),
        [A::LoadQueue, A::FinishIssue(3)]
    );
    assert_eq!(state.apply(E::Finished(3)), [A::FinishIssue(1)]);
}

#[test]
fn a_merge_conflict_gets_one_resolution_then_fails() {
    let (mut state, _) = run(
        2,
        &[
            E::Play,
            E::QueueLoaded(vec![1, 2]),
            E::Prepared(1),
            E::Prepared(2),
            E::AgentFinished(1),
            E::AgentFinished(2),
        ],
    );
    // The lock is released while the agent resolves the conflict.
    assert_eq!(
        state.apply(E::MergeConflict(1)),
        [A::ResolveConflict(1), A::FinishIssue(2)]
    );
    assert_eq!(step(&state, 1), Some(S::ResolvingConflict));
    assert_eq!(state.apply(E::AgentFinished(1)), NONE);
    assert_eq!(
        state.apply(E::Finished(2)),
        [A::LoadQueue, A::FinishIssue(1)]
    );
    assert_eq!(state.apply(E::MergeConflict(1)), [A::FailIssue(1)]);
    assert_eq!(step(&state, 1), Some(S::Failing));
}

#[test]
fn stopping_one_issue_keeps_the_others_and_refills() {
    let (mut state, _) = run(
        2,
        &[
            E::Play,
            E::QueueLoaded(vec![1, 2]),
            E::Prepared(1),
            E::Prepared(2),
        ],
    );
    assert_eq!(state.apply(E::StopIssue(1)), [A::AbortIssue(1)]);
    assert_eq!(step(&state, 1), Some(S::Stopping(StopWait::Abort)));
    assert_eq!(step(&state, 2), Some(S::Working));
    assert_eq!(state.mode(), M::Running);
    assert!(state.is_held(1));
    assert_eq!(state.apply(E::Finished(1)), [A::LoadQueue]);
    // The stopped issue is back in the queue but not picked again; the next one is.
    assert_eq!(
        state.apply(E::QueueLoaded(vec![1, 3])),
        [A::PrepareIssue { issue: 3, slot: 1 }]
    );
}

#[test]
fn stopping_a_waiting_finisher_leaves_the_queue() {
    let (mut state, _) = run(
        2,
        &[
            E::Play,
            E::QueueLoaded(vec![1, 2]),
            E::Prepared(1),
            E::Prepared(2),
            E::AgentFinished(1),
            E::AgentFinished(2),
        ],
    );
    assert_eq!(state.apply(E::StopIssue(2)), [A::AbortIssue(2)]);
    // Issue 1 still finishes; nothing waits behind it.
    let actions = state.apply(E::Finished(1));
    assert!(!actions.contains(&A::FinishIssue(2)));
}

#[test]
fn lowering_the_limit_never_aborts_runs() {
    let (mut state, _) = run(3, &[E::Play, E::QueueLoaded(vec![1, 2, 3])]);
    assert_eq!(state.apply(E::SetMaxParallel(1)), NONE);
    assert_eq!(state.runs().len(), 3);
    state.apply(E::PrepareFailed(1));
    assert_eq!(state.apply(E::Finished(1)), NONE);
    assert_eq!(state.max_parallel(), 1);
    // Raising it picks right away; out-of-range values are clamped.
    assert_eq!(state.apply(E::SetMaxParallel(9)), [A::LoadQueue]);
    assert_eq!(state.max_parallel(), super::MAX_PARALLEL);
    assert_eq!(FleetState::new(0).max_parallel(), 1);
}

#[test]
fn global_stop_ends_every_run() {
    let (mut state, actions) = run(
        3,
        &[
            E::Play,
            E::QueueLoaded(vec![1, 2, 3]),
            E::Prepared(2),
            E::Prepared(3),
            E::AgentFinished(3),
            E::Stop,
        ],
    );
    assert!(actions.ends_with(&[A::AbortIssue(2)]));
    assert_eq!(state.label(), "Stopping…");
    assert!(state.is_active());
    state.apply(E::Prepared(1));
    state.apply(E::Finished(1));
    state.apply(E::Finished(2));
    assert_eq!(state.mode(), M::Stopping);
    assert_eq!(state.apply(E::Finished(3)), NONE);
    assert_eq!(state.mode(), M::Idle);
    assert!(!state.is_active());
}

// --- Review fixes: held issues, conflict phase, refill. ---

#[test]
fn a_stopped_single_run_is_not_restarted_and_the_pilot_rests() {
    // One slot, as on main: stopping the only run never restarts it.
    let (mut state, _) = run(1, &[E::Play, E::QueueLoaded(vec![5]), E::Prepared(5)]);
    assert_eq!(state.apply(E::StopIssue(5)), [A::AbortIssue(5)]);
    assert_eq!(state.apply(E::Finished(5)), [A::LoadQueue]);
    // Only the held issue is ready: rest as with an empty queue.
    assert_eq!(state.apply(E::QueueLoaded(vec![5])), [A::NotifyQueueEmpty]);
    assert_eq!(state.mode(), M::Idle);
    // The next Play picks it again.
    assert_eq!(state.apply(E::Play), [A::LoadQueue]);
    assert!(!state.is_held(5));
    assert_eq!(
        state.apply(E::QueueLoaded(vec![5])),
        [A::PrepareIssue { issue: 5, slot: 1 }]
    );
}

#[test]
fn held_issues_are_released_by_a_global_stop_but_not_by_retry_now() {
    let (mut state, _) = run(
        2,
        &[
            E::Play,
            E::QueueLoaded(vec![1, 2]),
            E::Prepared(1),
            E::Prepared(2),
        ],
    );
    state.apply(E::StopIssue(1));
    // "Retry now" while running keeps the issue held.
    state.apply(E::Play);
    assert!(state.is_held(1));
    state.apply(E::Stop);
    assert!(!state.is_held(1));
    // Stopping an issue that does not run holds nothing.
    state.apply(E::StopIssue(9));
    assert!(!state.is_held(9));
}

#[test]
fn the_conflict_phase_survives_a_provider_change_and_a_wait() {
    let (mut state, _) = run(
        1,
        &[
            E::Play,
            E::QueueLoaded(vec![1]),
            E::Prepared(1),
            E::AgentFinished(1),
            E::MergeConflict(1),
        ],
    );
    assert!(state.run(1).is_some_and(|run| run.resolving_conflict));
    assert_eq!(
        state.apply(E::ProviderFailed(1)),
        [A::StartAgent {
            issue: 1,
            from: 1,
            conflict: true
        }]
    );
    state.apply(E::NoProviderAvailable(1));
    assert_eq!(step(&state, 1), Some(S::Waiting));
    assert_eq!(
        state.apply(E::RetryDue(1)),
        [A::StartAgent {
            issue: 1,
            from: 0,
            conflict: true
        }]
    );
    assert_eq!(step(&state, 1), Some(S::ResolvingConflict));
    assert_eq!(state.apply(E::AgentFinished(1)), [A::FinishIssue(1)]);
    assert!(state.run(1).is_some_and(|run| !run.resolving_conflict));
}

#[test]
fn a_resolved_conflict_finishes_before_runs_that_waited_longer() {
    let (mut state, _) = run(
        3,
        &[
            E::Play,
            E::QueueLoaded(vec![1, 2, 3]),
            E::Prepared(1),
            E::Prepared(2),
            E::Prepared(3),
            E::AgentFinished(1),
            E::AgentFinished(2),
        ],
    );
    // #1 conflicts; #2 takes the lock while #1 resolves; #3 waits behind #2.
    state.apply(E::MergeConflict(1));
    state.apply(E::AgentFinished(3));
    state.apply(E::AgentFinished(1));
    let actions = state.apply(E::Finished(2));
    assert!(actions.contains(&A::FinishIssue(1)));
    assert_eq!(step(&state, 3), Some(S::AwaitingFinish));
}

#[test]
fn only_runs_with_a_working_agent_use_their_provider() {
    let (mut state, _) = run(2, &[E::Play, E::QueueLoaded(vec![1, 2]), E::Prepared(1)]);
    assert!(state.agent_running(1));
    assert!(!state.agent_running(2));
    state.apply(E::AgentFinished(1));
    assert!(!state.agent_running(1));
}

#[test]
fn every_run_gets_its_own_generation() {
    let (mut state, _) = run(1, &[E::Play, E::QueueLoaded(vec![5]), E::Prepared(5)]);
    let first = state.run(5).map(|run| run.generation);
    state.apply(E::Stop);
    state.apply(E::Finished(5));
    state.apply(E::Play);
    state.apply(E::QueueLoaded(vec![5]));
    assert_ne!(state.run(5).map(|run| run.generation), first);
}

#[test]
fn free_slots_are_refilled_on_the_timer_while_other_runs_work() {
    // A failed refill load with a run in flight schedules a refill.
    let (mut state, _) = run(2, &[E::Play, E::QueueLoaded(vec![1, 2]), E::Prepared(1)]);
    state.apply(E::PrepareFailed(2));
    assert_eq!(state.apply(E::Finished(2)), [A::LoadQueue]);
    assert_eq!(state.apply(E::QueueFailed), [A::ScheduleRefill]);
    assert!(state.wants_refill());
    assert_eq!(state.apply(E::RefillDue), [A::LoadQueue, A::CancelRefill]);
    // Still nothing ready: look again later.
    assert_eq!(state.apply(E::QueueLoaded(vec![])), [A::ScheduleRefill]);
    // A full house needs no refill.
    assert_eq!(state.apply(E::SetMaxParallel(1)), [A::CancelRefill]);
    assert_eq!(state.apply(E::RefillDue), NONE);
}

#[test]
fn no_refill_is_scheduled_while_resting() {
    // Nothing ready and nothing running: the Pilot rests without a timer.
    let (_, actions) = run(2, &[E::Play, E::QueueLoaded(vec![])]);
    assert_eq!(actions, [A::LoadQueue, A::NotifyQueueEmpty]);
    let (_, actions) = run(2, &[E::Play, E::QueueFailed, E::RefillDue]);
    assert_eq!(actions, [A::LoadQueue]);
    // Pausing drops a scheduled refill.
    let (mut state, _) = run(2, &[E::Play, E::QueueLoaded(vec![1]), E::Prepared(1)]);
    assert_eq!(state.apply(E::Pause), [A::CancelRefill]);
}
