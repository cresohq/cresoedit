//! Usage-limit reset credits on a Codex account row: how many the account has, the
//! **Reset limit** button, its confirmation, and what the redemption did.

use std::time::{SystemTime, UNIX_EPOCH};

use creso_agents::{AccountProfile, ProviderId};
use creso_ui_agents::reset_credits::{ResetCreditStore, confirm_detail, credits_summary};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, Stateful, StatefulInteractiveElement, Styled,
    Window, div,
};
use jiff::tz::TimeZone;

use crate::workspace::CresoWorkspace;

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// "2 resets available · first expires …" and the result of the last redemption, under the
/// account's name. Nothing for accounts without credits or other providers.
pub(super) fn credits_lines(
    provider: ProviderId,
    profile: &AccountProfile,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    if provider != ProviderId::Codex {
        return None;
    }
    let account = ResetCreditStore::account(&profile.id, cx)?;
    let summary = account
        .credits
        .as_ref()
        .and_then(|credits| credits_summary(credits, now_secs(), &TimeZone::system()));
    if summary.is_none() && account.notice.is_none() {
        return None;
    }
    let theme = cx.theme();
    Some(
        div()
            .flex()
            .flex_col()
            .children(summary.map(|text| div().text_xs().text_color(theme.foreground).child(text)))
            .children(account.notice.as_ref().map(|notice| {
                div()
                    .text_xs()
                    .text_color(if notice.ok {
                        theme.success
                    } else {
                        theme.warning
                    })
                    .child(notice.text.clone())
            })),
    )
}

/// **Reset limit** for a Codex account with at least one available credit; disabled with
/// progress while a redemption runs.
pub(super) fn reset_button(
    provider: ProviderId,
    idx: usize,
    profile: &AccountProfile,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Stateful<Div>> {
    if provider != ProviderId::Codex {
        return None;
    }
    let account = ResetCreditStore::account(&profile.id, cx)?;
    let available = account
        .credits
        .as_ref()
        .is_some_and(|credits| credits.available(now_secs()) > 0);
    if !available && !account.redeeming {
        return None;
    }
    let theme = cx.theme();
    let button = div()
        .id(("profile-reset-limit", (provider as usize) * 100 + idx))
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .bg(theme.secondary)
        .border_1()
        .border_color(theme.border)
        .text_xs();
    if account.redeeming {
        return Some(
            button
                .text_color(theme.muted_foreground)
                .child(tr!("agents.reset_credits.resetting")),
        );
    }
    let hover_bg = theme.secondary_hover;
    let profile_id = profile.id.clone();
    Some(
        button
            .text_color(theme.foreground)
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_click(cx.listener(move |_, _, window, cx| {
                confirm_reset(&profile_id, window, cx);
            }))
            .child(tr!("agents.reset_credits.reset_limit")),
    )
}

/// Asks before redeeming one credit of `profile_id`'s account, naming the account, the credit,
/// and its expiry.
fn confirm_reset(profile_id: &str, window: &mut Window, cx: &mut Context<'_, CresoWorkspace>) {
    let Some(profile) = cx
        .try_global::<creso_ui_shared::agent_profiles::SharedAgentProfiles>()
        .and_then(|shared| shared.config.profile_by_id(profile_id).cloned())
    else {
        return;
    };
    let credit = ResetCreditStore::account(profile_id, cx)
        .and_then(|account| account.credits.as_ref())
        .and_then(|credits| credits.next_credit(now_secs()).cloned());
    let account_name = profile.account_hint.as_ref().map_or_else(
        || profile.label.clone(),
        |hint| format!("{} ({hint})", profile.label),
    );
    let detail = confirm_detail(&account_name, credit.as_ref(), &TimeZone::system());
    let answer = crate::modals::ConfirmDialog::new(
        "codex-reset-limit",
        tr!("agents.reset_credits.reset_usage_limit"),
    )
    .detail(detail)
    .secondary(tr!("common.cancel"))
    .primary(tr!("agents.reset_credits.reset_limit"))
    .open(window, cx);
    let profile_id = profile.id;
    let credit_id = credit.map(|credit| credit.id);
    cx.spawn_in(window, async move |_, cx| {
        if answer.await != Some(1) {
            return;
        }
        let _ = cx.update(|_, cx| ResetCreditStore::redeem(&profile_id, credit_id, cx));
    })
    .detach();
}
