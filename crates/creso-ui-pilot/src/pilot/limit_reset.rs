//! Runs that wait for a provider retry as soon as an account's usage limit is lifted: after the
//! user redeemed a reset credit in Settings → Providers, or when the provider reset the limit
//! before the reported time (`creso_ui_agents`' early reset check, which reads the accounts
//! published by [`PilotProject::publish_limit_waits`]).

use creso_chats_client::protocol::{Command, LimitLift, LimitResetAccount};
use std::collections::BTreeSet;

use creso_core::clock::unix_secs;
use creso_kit::{App, Context};
use creso_pilot::{LimitKey, release_account};
use creso_ui_agents::chats;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

use super::PilotHub;
use super::project::PilotProject;

/// Tells every project's Pilot that `account`'s limit was lifted (registered once).
pub(super) fn on_limit_lifted(account: &LimitResetAccount, lift: LimitLift, cx: &mut App) {
    for project in PilotHub::all(cx) {
        project.update(cx, |pilot, cx| pilot.account_limit_reset(account, lift, cx));
    }
}

impl PilotProject {
    /// Forgets `account`'s limit and retries every waiting run that uses the account now. An
    /// early lift (a read without a full quota window) only counts for a limit the windows
    /// showed: a limit known only from an error message would just be hit again.
    fn account_limit_reset(
        &mut self,
        account: &LimitResetAccount,
        lift: LimitLift,
        cx: &mut Context<'_, Self>,
    ) {
        let active = cx.try_global::<SharedAgentProfiles>().and_then(|shared| {
            shared
                .config
                .active_profile(account.provider)
                .map(|profile| profile.id.clone())
        });
        let early = lift == LimitLift::Early;
        let cleared = self.limits.clear_account(
            account.provider,
            &account.profile_id,
            active.as_deref(),
            early,
        );
        if early && !cleared {
            return;
        }
        let retry_due = &self.retry_due;
        let mut due = Vec::new();
        for (issue, run) in &mut self.runs {
            let on_account = release_account(
                &run.providers,
                &mut run.availability,
                account.provider,
                &account.profile_id,
                active.as_deref(),
            );
            if on_account && retry_due.at(*issue).is_some() {
                due.push(*issue);
            }
        }
        if due.is_empty() && !cleared {
            return;
        }
        let now = unix_secs();
        for issue in &due {
            self.retry_due.schedule(*issue, now);
        }
        tracing::info!(
            ?due,
            provider = %account.provider,
            "Usage limit lifted; Creso Pilot retries waiting runs now"
        );
        self.arm_retry_timer(cx);
        self.publish_limit_waits(cx);
        self.changed(cx);
    }

    /// Publishes the accounts whose limit this project's waiting runs wait on (limits the quota
    /// windows showed), so the agent registry checks them for an early reset (nothing while no
    /// run waits).
    pub(super) fn publish_limit_waits(&mut self, cx: &mut App) {
        let now = unix_secs();
        let waits: Vec<(_, _)> = self
            .runs
            .iter()
            .filter(|(issue, _)| self.retry_due.at(**issue).is_some())
            .flat_map(|(_, run)| run.providers.iter())
            .filter(|entry| self.limits.is_limited_in_windows(entry, now))
            .map(LimitKey::of)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|key| (key.provider, key.profile_id))
            .collect();
        if self.published_waits == waits {
            return;
        }
        self.published_waits.clone_from(&waits);
        let command = Command::PilotWaits {
            project: self.project.clone(),
            accounts: waits,
        };
        chats::tell(command, cx);
    }
}
