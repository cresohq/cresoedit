//! Fixed footer of the setup wizard card (**Back** and the primary button).

use creso_kit::component::ActiveTheme;
use creso_kit::component::Sizable as _;
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::{
    Context, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div,
    prelude::FluentBuilder as _,
};

use super::{OnboardingState, OnboardingStep};
use crate::workspace::CresoWorkspace;

/// Label of the primary footer button on `step`.
fn primary_label(step: OnboardingStep, is_rerun: bool, has_project: bool) -> &'static str {
    match step {
        OnboardingStep::GoodToKnow if is_rerun => tr!("common.done"),
        OnboardingStep::GoodToKnow => tr!("onboarding.footer.get_started"),
        OnboardingStep::Project if !has_project => tr!("onboarding.footer.skip_for_now"),
        _ => tr!("common.continue"),
    }
}

/// Renders the footer for the wizard's current `state`.
pub(super) fn render(
    ws: &CresoWorkspace,
    state: &OnboardingState,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let step = state.step;
    let has_project = ws.explorer.root_path().is_some()
        || state.open_project_name.is_some()
        || !state.project.selected.is_empty();
    let primary_label = primary_label(step, state.is_rerun, has_project);
    let has_back = step.previous().is_some();

    div()
        .flex()
        .flex_none()
        .flex_row()
        .items_center()
        .justify_between()
        .pt_2()
        .border_t_1()
        .border_color(theme.border)
        .child(div().when(has_back, |slot| {
            slot.child(
                Button::new("onboarding-back")
                    .small()
                    .ghost()
                    .label(tr!("common.back"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.retreat_onboarding(window, cx);
                    })),
            )
        }))
        .child(
            div()
                .id("onboarding-primary")
                .px_4()
                .py_2()
                .rounded_md()
                .cursor_pointer()
                .bg(theme.primary)
                .text_sm()
                .text_color(theme.primary_foreground)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.advance_onboarding(window, cx);
                }))
                .child(primary_label),
        )
}

#[cfg(test)]
mod tests {
    use super::{OnboardingStep, primary_label};

    #[test]
    fn primary_label_matches_step() {
        assert_eq!(
            primary_label(OnboardingStep::Welcome, false, false),
            "Continue"
        );
        assert_eq!(
            primary_label(OnboardingStep::Project, false, false),
            "Skip for now"
        );
        assert_eq!(
            primary_label(OnboardingStep::Project, false, true),
            "Continue"
        );
        assert_eq!(
            primary_label(OnboardingStep::GoodToKnow, false, false),
            "Get started"
        );
        assert_eq!(
            primary_label(OnboardingStep::GoodToKnow, true, false),
            "Done"
        );
    }
}
