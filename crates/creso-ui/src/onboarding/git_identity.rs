//! Interactive Git identity wizard step: lazily probes the effective Git commit identity off
//! the UI thread, lets the user confirm/save it as a CresoEdit Git profile or create a new
//! profile through [`crate::workspace::git_profiles`], and stays skippable.

use creso_core::GitProfile;
use creso_git::{GitIdentity, GitRepo};
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::input::{Input, InputState};
use creso_kit::component::{ActiveTheme, Disableable as _, Sizable as _};
use creso_kit::{
    AppContext as _, Context, Div, Entity, InteractiveElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px, rems,
};
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;

use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;
use crate::workspace::git_profiles::{
    default_git_profile_label, find_matching_git_profile, initial_git_profile_inputs,
};

/// Background probe state for Git's effective commit identity.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum GitIdentityProbe {
    #[default]
    NotStarted,
    Checking,
    Loaded(Option<GitIdentity>),
}

/// Presentation state of the detected Git identity relative to saved CresoEdit profiles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GitIdentityStatus {
    Checking,
    SavedProfile {
        identity: GitIdentity,
        profile_label: String,
    },
    DetectedUnsaved(GitIdentity),
    Unconfigured,
}

/// Interactive state held for the Git identity step while the wizard is open.
pub(crate) struct GitIdentityStepState {
    pub(crate) probe: GitIdentityProbe,
    pub(crate) label_input: Entity<InputState>,
    pub(crate) name_input: Entity<InputState>,
    pub(crate) email_input: Entity<InputState>,
    pub(crate) feedback: Option<String>,
}

impl GitIdentityStepState {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<'_, CresoWorkspace>) -> Self {
        let label_input = cx.new(|cx| {
            InputState::new(window, cx).localized_placeholder(
                || tr!("onboarding.git_identity.profile_label_e_g_work_optional"),
                window,
                cx,
            )
        });
        let name_input = cx.new(|cx| InputState::new(window, cx).placeholder("user.name"));
        let email_input = cx.new(|cx| InputState::new(window, cx).placeholder("user.email"));
        Self {
            probe: GitIdentityProbe::NotStarted,
            label_input,
            name_input,
            email_input,
            feedback: None,
        }
    }
}

/// Classifies the probed Git identity against saved CresoEdit profiles.
#[must_use]
pub(crate) fn classify_git_identity(
    probe: &GitIdentityProbe,
    profiles: &[GitProfile],
) -> GitIdentityStatus {
    match probe {
        GitIdentityProbe::NotStarted | GitIdentityProbe::Checking => GitIdentityStatus::Checking,
        GitIdentityProbe::Loaded(Some(identity)) if identity.is_complete() => {
            find_matching_git_profile(identity, profiles).map_or_else(
                || GitIdentityStatus::DetectedUnsaved(identity.clone()),
                |profile| GitIdentityStatus::SavedProfile {
                    identity: identity.clone(),
                    profile_label: profile.label.clone(),
                },
            )
        }
        GitIdentityProbe::Loaded(_) => GitIdentityStatus::Unconfigured,
    }
}

/// Whether the manual create-profile form has both required fields filled in.
#[must_use]
pub(crate) fn can_save_profile_form(name: &str, email: &str) -> bool {
    !name.trim().is_empty() && !email.trim().is_empty()
}

/// Starts probing Git's effective commit identity in the background when the step first opens.
pub(super) fn enter_step(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let should_probe = matches!(
        &ws.modal.active,
        Some(ActiveModal::Onboarding(state))
            if state.git_identity.probe == GitIdentityProbe::NotStarted
    );
    if !should_probe {
        return;
    }
    if let Some(ActiveModal::Onboarding(state)) = &mut ws.modal.active {
        state.git_identity.probe = GitIdentityProbe::Checking;
    }
    let repo = ws.git.repo.clone();
    cx.spawn_in(window, async move |this, cx| {
        let result = cx
            .background_executor()
            .spawn(
                async move { repo.map_or_else(GitRepo::global_identity, |repo| repo.identity()) },
            )
            .await;
        let detected = result
            .inspect_err(|err| tracing::warn!(%err, "Could not read the Git identity"))
            .ok()
            .filter(|id| !id.name.trim().is_empty() || !id.email.trim().is_empty());
        let _ = this.update_in(cx, |ws, window, cx| {
            let (prefill_name, prefill_email) =
                initial_git_profile_inputs(detected.as_ref(), &ws.config.git_profiles);
            if let Some(ActiveModal::Onboarding(state)) = &mut ws.modal.active {
                state.git_identity.probe = GitIdentityProbe::Loaded(detected);
                if state
                    .git_identity
                    .name_input
                    .read(cx)
                    .value()
                    .trim()
                    .is_empty()
                    && !prefill_name.is_empty()
                {
                    state.git_identity.name_input.update(cx, |input, cx| {
                        input.set_value(prefill_name, window, cx);
                    });
                }
                if state
                    .git_identity
                    .email_input
                    .read(cx)
                    .value()
                    .trim()
                    .is_empty()
                    && !prefill_email.is_empty()
                {
                    state.git_identity.email_input.update(cx, |input, cx| {
                        input.set_value(prefill_email, window, cx);
                    });
                }
                cx.notify();
            }
        });
    })
    .detach();
}

/// Renders the Git identity step.
pub(super) fn render_step(
    ws: &CresoWorkspace,
    step_state: &GitIdentityStepState,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let status = classify_git_identity(&step_state.probe, &ws.config.git_profiles);
    let current_name = step_state.name_input.read(cx).value();
    let current_email = step_state.email_input.read(cx).value();
    let can_save_form = can_save_profile_form(&current_name, &current_email);

    let mut content = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_lg()
                        .font_weight(creso_kit::FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(tr!("onboarding.git_identity.git_identity_for_commits")),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(tr!(
                            "onboarding.git_identity.confirm_the_name_and_email_git"
                        )),
                ),
        )
        .child(render_detected_card(&status, cx));

    if !ws.config.git_profiles.is_empty() {
        content = content.child(render_saved_profiles(ws, cx));
    }

    content = content.child(
        div()
            .id("onboarding-git-profile-form")
            .flex()
            .flex_col()
            .gap_2()
            .pt_2()
            .border_t_1()
            .border_color(theme.border)
            // Keep focus on text fields instead of letting the card's click handler steal it.
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .text_xs()
                    .font_weight(creso_kit::FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(tr!("onboarding.git_identity.create_a_cresoedit_git_profile")),
            )
            .child(Input::new(&step_state.label_input))
            .child(Input::new(&step_state.name_input))
            .child(Input::new(&step_state.email_input))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        Button::new("onboarding-git-save-profile")
                            .small()
                            .primary()
                            .label(tr!("onboarding.git_identity.save_profile"))
                            .disabled(!can_save_form)
                            .on_click(cx.listener(|this, _, window, cx| {
                                save_profile_from_form(this, window, cx);
                            })),
                    )
                    .children(step_state.feedback.as_ref().map(|msg| {
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .truncate()
                            .child(msg.clone())
                    })),
            ),
    );

    content
}

fn render_detected_card(status: &GitIdentityStatus, cx: &Context<'_, CresoWorkspace>) -> Div {
    let theme = cx.theme();
    let card = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .px_3()
        .py_2p5()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.secondary.opacity(0.45));

    match status {
        GitIdentityStatus::Checking => card.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr!("onboarding.git_identity.checking_git_configuration")),
        ),
        GitIdentityStatus::SavedProfile {
            identity,
            profile_label,
        } => card.child(render_identity_summary(identity, cx)).child(
            div()
                .text_xs()
                .px_2()
                .py_0p5()
                .rounded_sm()
                .bg(theme.secondary)
                .text_color(theme.success)
                .flex_shrink_0()
                .child(tr!("onboarding.git_identity.profile", profile_label)),
        ),
        GitIdentityStatus::DetectedUnsaved(identity) => {
            let detected = identity.clone();
            card.child(render_identity_summary(identity, cx)).child(
                div()
                    .id("onboarding-git-confirm-wrap")
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        Button::new("onboarding-git-confirm-detected")
                            .xsmall()
                            .label(tr!("onboarding.git_identity.save_as_profile"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                save_detected_identity(this, &detected, window, cx);
                            })),
                    ),
            )
        }
        GitIdentityStatus::Unconfigured => card.child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .text_xs()
                        .font_weight(creso_kit::FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(tr!(
                            "onboarding.git_identity.no_git_identity_configured_yet"
                        )),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr!(
                            "onboarding.git_identity.create_a_cresoedit_git_profile_below"
                        )),
                ),
        ),
    }
}

fn render_identity_summary(identity: &GitIdentity, cx: &Context<'_, CresoWorkspace>) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .flex_col()
        .min_w(px(0.))
        .flex_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr!("onboarding.git_identity.git_commit_identity")),
        )
        .child(
            div()
                .text_sm()
                .font_weight(creso_kit::FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .truncate()
                .child(identity.display_label()),
        )
}

fn render_saved_profiles(ws: &CresoWorkspace, cx: &Context<'_, CresoWorkspace>) -> Div {
    let theme = cx.theme();
    let mut rows = div()
        .id("onboarding-git-saved-profiles")
        .flex()
        .flex_col()
        .gap_1()
        .max_h(rems(6.5))
        .overflow_y_scroll();
    for profile in &ws.config.git_profiles {
        rows = rows.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_sm()
                .bg(theme.secondary.opacity(0.35))
                .child(
                    div()
                        .text_xs()
                        .font_weight(creso_kit::FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(profile.label.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .truncate()
                        .child(format!("{} <{}>", profile.name, profile.email)),
                ),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr!("onboarding.git_identity.saved_cresoedit_git_profiles")),
        )
        .child(rows)
}

fn save_detected_identity(
    ws: &mut CresoWorkspace,
    identity: &GitIdentity,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let label = default_git_profile_label(identity, &ws.config.git_profiles);
    let apply_now = ws.git.repo.is_some();
    ws.add_git_profile(
        &label,
        &identity.name,
        &identity.email,
        apply_now,
        window,
        cx,
    );
    if let Some(ActiveModal::Onboarding(state)) = &mut ws.modal.active {
        let current_name = state.git_identity.name_input.read(cx).value();
        let current_email = state.git_identity.email_input.read(cx).value();
        if current_name.trim() == identity.name.trim()
            && current_email
                .trim()
                .eq_ignore_ascii_case(identity.email.trim())
        {
            state
                .git_identity
                .name_input
                .update(cx, |input, cx| input.set_value("", window, cx));
            state
                .git_identity
                .email_input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        state.git_identity.feedback = Some(tr!("onboarding.git_identity.saved_profile_2", label));
    }
    cx.notify();
}

fn save_profile_from_form(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let (label, name, email) = match &ws.modal.active {
        Some(ActiveModal::Onboarding(state)) => (
            state.git_identity.label_input.read(cx).value().to_string(),
            state.git_identity.name_input.read(cx).value().to_string(),
            state.git_identity.email_input.read(cx).value().to_string(),
        ),
        _ => return,
    };
    if !can_save_profile_form(&name, &email) {
        return;
    }
    let resolved_label = if label.trim().is_empty() {
        default_git_profile_label(
            &GitIdentity {
                name: name.trim().to_owned(),
                email: email.trim().to_owned(),
            },
            &ws.config.git_profiles,
        )
    } else {
        label.trim().to_owned()
    };
    let apply_now = ws.git.repo.is_some();
    ws.add_git_profile(&resolved_label, &name, &email, apply_now, window, cx);
    if let Some(ActiveModal::Onboarding(state)) = &mut ws.modal.active {
        if apply_now {
            state.git_identity.probe = GitIdentityProbe::Loaded(Some(GitIdentity {
                name: name.trim().to_owned(),
                email: email.trim().to_owned(),
            }));
        }
        state
            .git_identity
            .label_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        state
            .git_identity
            .name_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        state
            .git_identity
            .email_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        state.git_identity.feedback =
            Some(tr!("onboarding.git_identity.saved_profile", resolved_label));
    }
    cx.notify();
}

#[cfg(test)]
mod tests {
    use creso_core::GitProfile;
    use creso_git::GitIdentity;

    use super::{
        GitIdentityProbe, GitIdentityStatus, can_save_profile_form, classify_git_identity,
    };

    #[test]
    fn classifies_checking_unconfigured_unsaved_and_saved_identities() {
        let profiles = vec![GitProfile::new("Work", "Ada Lovelace", "ada@example.com")];
        assert_eq!(
            classify_git_identity(&GitIdentityProbe::NotStarted, &profiles),
            GitIdentityStatus::Checking
        );
        assert_eq!(
            classify_git_identity(&GitIdentityProbe::Checking, &profiles),
            GitIdentityStatus::Checking
        );
        assert_eq!(
            classify_git_identity(&GitIdentityProbe::Loaded(None), &profiles),
            GitIdentityStatus::Unconfigured
        );

        let matching = GitIdentity {
            name: String::from("Ada Lovelace"),
            email: String::from("ADA@example.com"),
        };
        assert_eq!(
            classify_git_identity(&GitIdentityProbe::Loaded(Some(matching.clone())), &profiles),
            GitIdentityStatus::SavedProfile {
                identity: matching,
                profile_label: String::from("Work"),
            }
        );

        let unsaved = GitIdentity {
            name: String::from("Grace Hopper"),
            email: String::from("grace@example.com"),
        };
        assert_eq!(
            classify_git_identity(&GitIdentityProbe::Loaded(Some(unsaved.clone())), &profiles),
            GitIdentityStatus::DetectedUnsaved(unsaved)
        );
    }

    #[test]
    fn form_requires_non_empty_name_and_email() {
        assert!(!can_save_profile_form("", "ada@example.com"));
        assert!(!can_save_profile_form("Ada", "  "));
        assert!(can_save_profile_form("Ada", "ada@example.com"));
    }
}
