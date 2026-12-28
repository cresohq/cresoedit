//! Retrying runs that wait for a provider: one timer for the earliest retry of all runs.
//!
//! Each waiting run has its own retry time ([`RetrySchedule`]). Only one timer runs, for the
//! earliest of them; when it fires, every run that is due retries and the timer is armed for
//! the next one. The same timer loads the queue again for free slots while other runs work
//! (the coordinator's refill). Without waiting runs or a refill there is no timer.

use std::collections::BTreeMap;
use std::time::Duration;

use creso_core::clock::unix_secs;
use creso_kit::Context;
use creso_pilot::{
    FleetEvent, PilotSettings, ProviderAvailability, StopReason, retry_delay, unavailable_providers,
};

use super::project::PilotProject;

/// When each waiting run retries (Unix seconds, by issue).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RetrySchedule {
    due: BTreeMap<u64, u64>,
    /// When the queue is loaded again for free slots.
    refill: Option<u64>,
}

impl RetrySchedule {
    /// Sets (or moves) the retry of `issue`.
    pub(crate) fn schedule(&mut self, issue: u64, at: u64) {
        self.due.insert(issue, at);
    }

    /// Drops the retry of `issue`; `true` when it had one.
    pub(crate) fn cancel(&mut self, issue: u64) -> bool {
        self.due.remove(&issue).is_some()
    }

    /// When `issue` retries, if it waits.
    pub(crate) fn at(&self, issue: u64) -> Option<u64> {
        self.due.get(&issue).copied()
    }

    /// Sets (or moves) the refill of free slots.
    pub(crate) const fn schedule_refill(&mut self, at: u64) {
        self.refill = Some(at);
    }

    /// Drops the refill; `true` when one was scheduled.
    pub(crate) const fn cancel_refill(&mut self) -> bool {
        self.refill.take().is_some()
    }

    /// Removes the refill when it is due at `now`; `true` when it was.
    pub(crate) fn take_refill(&mut self, now: u64) -> bool {
        if self.refill.is_some_and(|at| at <= now) {
            self.refill = None;
            return true;
        }
        false
    }

    /// The earliest retry of all runs, or the refill when it comes first.
    pub(crate) fn next(&self) -> Option<u64> {
        self.due.values().copied().chain(self.refill).min()
    }

    /// Removes and returns the issues whose retry is due at `now`, earliest first.
    pub(crate) fn take_due(&mut self, now: u64) -> Vec<u64> {
        let mut due: Vec<(u64, u64)> = self
            .due
            .iter()
            .filter(|(_, at)| **at <= now)
            .map(|(issue, at)| (*at, *issue))
            .collect();
        due.sort_unstable();
        for (_, issue) in &due {
            self.due.remove(issue);
        }
        due.into_iter().map(|(_, issue)| issue).collect()
    }
}

impl PilotProject {
    /// Schedules the retry of `issue` (no provider is available) and starts a new round for it:
    /// providers that failed get another chance, known limits stay.
    pub(super) fn schedule_retry(&mut self, issue: u64, cx: &Context<'_, Self>) {
        let interval = self
            .settings
            .as_ref()
            .map_or(300, PilotSettings::retry_secs);
        let now = unix_secs();
        let Some(run) = self.runs.get_mut(&issue) else {
            return;
        };
        let delay = retry_delay(&run.availability, now, interval);
        let names: Vec<&str> = run
            .providers
            .iter()
            .map(|entry| entry.provider.display_name())
            .collect();
        run.waiting_reason = Some(StopReason::NoProvider(unavailable_providers(
            &names,
            &run.availability,
            &run.blocks,
            now,
        )));
        for (slot, block) in run.availability.iter_mut().zip(run.blocks.iter_mut()) {
            if *slot == ProviderAvailability::Unavailable {
                *slot = ProviderAvailability::Available;
                *block = None;
            }
        }
        run.last_failure = None;
        self.retry_due
            .schedule(issue, now.saturating_add(delay.as_secs()));
        self.arm_retry_timer(cx);
    }

    /// Drops the retry of `issue`.
    pub(super) fn cancel_retry(&mut self, issue: u64, cx: &Context<'_, Self>) {
        if self.retry_due.cancel(issue) {
            self.arm_retry_timer(cx);
        }
    }

    /// Loads the queue again for free slots after the retry interval.
    pub(super) fn schedule_refill(&mut self, cx: &Context<'_, Self>) {
        let interval = self
            .settings
            .as_ref()
            .map_or(300, PilotSettings::retry_secs);
        self.retry_due
            .schedule_refill(unix_secs().saturating_add(interval));
        self.arm_retry_timer(cx);
    }

    /// Drops the refill of free slots.
    pub(super) fn cancel_refill(&mut self, cx: &Context<'_, Self>) {
        if self.retry_due.cancel_refill() {
            self.arm_retry_timer(cx);
        }
    }

    /// Keeps exactly one timer for the earliest retry or refill (none while nothing is due).
    pub(super) fn arm_retry_timer(&mut self, cx: &Context<'_, Self>) {
        let Some(at) = self.retry_due.next() else {
            self.retry_task = None;
            return;
        };
        if self.retry_task.as_ref().is_some_and(|(due, _)| *due == at) {
            return;
        }
        let delay = Duration::from_secs(at.saturating_sub(unix_secs()));
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, Self::on_retry_timer);
        });
        self.retry_task = Some((at, task));
    }

    fn on_retry_timer(&mut self, cx: &mut Context<'_, Self>) {
        self.retry_task = None;
        let now = unix_secs();
        self.limits.clear_expired(now);
        for issue in self.retry_due.take_due(now) {
            self.dispatch(FleetEvent::RetryDue(issue), cx);
        }
        if self.retry_due.take_refill(now) {
            self.dispatch(FleetEvent::RefillDue, cx);
        }
        self.arm_retry_timer(cx);
        self.publish_limit_waits(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::RetrySchedule;

    #[test]
    fn the_earliest_retry_arms_the_timer_and_due_runs_are_taken_in_order() {
        let mut schedule = RetrySchedule::default();
        assert_eq!(schedule.next(), None);
        schedule.schedule(7, 300);
        schedule.schedule(3, 200);
        schedule.schedule(9, 100);
        assert_eq!(schedule.next(), Some(100));
        assert_eq!(schedule.at(3), Some(200));
        // Moving a retry replaces it.
        schedule.schedule(9, 250);
        assert_eq!(schedule.next(), Some(200));
        assert_eq!(schedule.take_due(260), vec![3, 9]);
        assert_eq!(schedule.next(), Some(300));
        assert_eq!(schedule.take_due(260), Vec::<u64>::new());
        assert!(schedule.cancel(7));
        assert!(!schedule.cancel(7));
        assert_eq!(schedule.next(), None);
    }

    #[test]
    fn the_refill_shares_the_timer_with_the_retries() {
        let mut schedule = RetrySchedule::default();
        schedule.schedule(4, 500);
        schedule.schedule_refill(300);
        assert_eq!(schedule.next(), Some(300));
        assert!(!schedule.take_refill(299));
        assert!(schedule.take_refill(300));
        assert!(!schedule.take_refill(300));
        assert_eq!(schedule.next(), Some(500));
        schedule.schedule_refill(900);
        assert!(schedule.cancel_refill());
        assert!(!schedule.cancel_refill());
        assert_eq!(schedule.next(), Some(500));
    }
}
