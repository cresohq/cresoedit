//! The steps of the first-run wizard and their order.

/// Steps shown by the first-run setup wizard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OnboardingStep {
    Welcome,
    /// Linux only: Ctrl shortcuts or the macOS layout on the Super key. Asked before the steps
    /// that mention shortcuts, so they show the chosen style.
    Shortcuts,
    Theme,
    Project,
    Agents,
    Features,
}

const MAC_STEPS: &[OnboardingStep] = &[
    OnboardingStep::Welcome,
    OnboardingStep::Theme,
    OnboardingStep::Project,
    OnboardingStep::Agents,
    OnboardingStep::Features,
];

const LINUX_STEPS: &[OnboardingStep] = &[
    OnboardingStep::Welcome,
    OnboardingStep::Shortcuts,
    OnboardingStep::Theme,
    OnboardingStep::Project,
    OnboardingStep::Agents,
    OnboardingStep::Features,
];

/// The steps of this platform, in order.
const fn steps() -> &'static [OnboardingStep] {
    if cfg!(target_os = "macos") {
        MAC_STEPS
    } else {
        LINUX_STEPS
    }
}

/// Total number of wizard steps (for the step indicator).
pub(crate) const fn step_count() -> usize {
    steps().len()
}

impl OnboardingStep {
    /// Returns the next step, or `None` when the wizard is finished.
    pub(crate) fn next(self) -> Option<Self> {
        next_in(steps(), self)
    }

    /// 1-based index for the step indicator.
    pub(crate) fn number(self) -> usize {
        number_in(steps(), self)
    }
}

fn next_in(steps: &[OnboardingStep], step: OnboardingStep) -> Option<OnboardingStep> {
    let index = steps.iter().position(|candidate| *candidate == step)?;
    steps.get(index + 1).copied()
}

fn number_in(steps: &[OnboardingStep], step: OnboardingStep) -> usize {
    steps
        .iter()
        .position(|candidate| *candidate == step)
        .map_or(1, |index| index + 1)
}

#[cfg(test)]
mod tests {
    use super::{LINUX_STEPS, MAC_STEPS, OnboardingStep, next_in, number_in, step_count, steps};

    #[test]
    fn mac_steps_advance_in_order_then_finish() {
        let next = |step| next_in(MAC_STEPS, step);
        assert_eq!(next(OnboardingStep::Welcome), Some(OnboardingStep::Theme));
        assert_eq!(next(OnboardingStep::Theme), Some(OnboardingStep::Project));
        assert_eq!(next(OnboardingStep::Project), Some(OnboardingStep::Agents));
        assert_eq!(next(OnboardingStep::Agents), Some(OnboardingStep::Features));
        assert_eq!(next(OnboardingStep::Features), None);
        // A step that is not part of the wizard ends it instead of looping.
        assert_eq!(next(OnboardingStep::Shortcuts), None);
        assert_eq!(number_in(MAC_STEPS, OnboardingStep::Welcome), 1);
        assert_eq!(number_in(MAC_STEPS, OnboardingStep::Features), 5);
    }

    #[test]
    fn linux_asks_for_the_shortcut_style_right_after_the_welcome() {
        let next = |step| next_in(LINUX_STEPS, step);
        assert_eq!(
            next(OnboardingStep::Welcome),
            Some(OnboardingStep::Shortcuts)
        );
        assert_eq!(next(OnboardingStep::Shortcuts), Some(OnboardingStep::Theme));
        assert_eq!(next(OnboardingStep::Features), None);
        assert_eq!(number_in(LINUX_STEPS, OnboardingStep::Shortcuts), 2);
        assert_eq!(number_in(LINUX_STEPS, OnboardingStep::Features), 6);
    }

    #[test]
    fn this_platform_uses_its_own_list() {
        let expected = if cfg!(target_os = "macos") {
            MAC_STEPS
        } else {
            LINUX_STEPS
        };
        assert_eq!(steps(), expected);
        assert_eq!(step_count(), expected.len());
        assert_eq!(OnboardingStep::Welcome.number(), 1);
        assert_eq!(OnboardingStep::Features.number(), step_count());
        assert_eq!(OnboardingStep::Features.next(), None);
    }
}
