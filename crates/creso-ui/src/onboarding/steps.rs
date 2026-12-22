//! The steps of the first-run wizard and their order.

/// Steps shown by the first-run setup wizard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OnboardingStep {
    Welcome,
    /// Linux only: Ctrl shortcuts or the macOS layout on the Super key. Asked before the steps
    /// that mention shortcuts, so they show the chosen style.
    Shortcuts,
    Theme,
    Agents,
    GitIdentity,
    Extensions,
    /// Optional download of a Whisper model for dictation.
    Dictation,
    Project,
    GoodToKnow,
}

/// macOS and Windows, where the shortcut style is fixed.
const MAC_STEPS: &[OnboardingStep] = &[
    OnboardingStep::Welcome,
    OnboardingStep::Theme,
    OnboardingStep::Agents,
    OnboardingStep::GitIdentity,
    OnboardingStep::Extensions,
    OnboardingStep::Dictation,
    OnboardingStep::Project,
    OnboardingStep::GoodToKnow,
];

const LINUX_STEPS: &[OnboardingStep] = &[
    OnboardingStep::Welcome,
    OnboardingStep::Shortcuts,
    OnboardingStep::Theme,
    OnboardingStep::Agents,
    OnboardingStep::GitIdentity,
    OnboardingStep::Extensions,
    OnboardingStep::Dictation,
    OnboardingStep::Project,
    OnboardingStep::GoodToKnow,
];

/// The steps of this platform, in order.
const fn steps() -> &'static [OnboardingStep] {
    if cfg!(any(target_os = "macos", windows)) {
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

    /// Returns the previous step, or `None` on the first step.
    pub(crate) fn previous(self) -> Option<Self> {
        previous_in(steps(), self)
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

fn previous_in(steps: &[OnboardingStep], step: OnboardingStep) -> Option<OnboardingStep> {
    let index = steps.iter().position(|candidate| *candidate == step)?;
    index
        .checked_sub(1)
        .and_then(|prev| steps.get(prev).copied())
}

fn number_in(steps: &[OnboardingStep], step: OnboardingStep) -> usize {
    steps
        .iter()
        .position(|candidate| *candidate == step)
        .map_or(1, |index| index + 1)
}

#[cfg(test)]
mod tests {
    use super::{
        LINUX_STEPS, MAC_STEPS, OnboardingStep, next_in, number_in, previous_in, step_count, steps,
    };

    #[test]
    fn mac_steps_advance_and_retreat_in_order() {
        let next = |step| next_in(MAC_STEPS, step);
        let prev = |step| previous_in(MAC_STEPS, step);
        assert_eq!(next(OnboardingStep::Welcome), Some(OnboardingStep::Theme));
        assert_eq!(next(OnboardingStep::Theme), Some(OnboardingStep::Agents));
        assert_eq!(
            next(OnboardingStep::Agents),
            Some(OnboardingStep::GitIdentity)
        );
        assert_eq!(
            next(OnboardingStep::GitIdentity),
            Some(OnboardingStep::Extensions)
        );
        assert_eq!(
            next(OnboardingStep::Extensions),
            Some(OnboardingStep::Dictation)
        );
        assert_eq!(
            next(OnboardingStep::Dictation),
            Some(OnboardingStep::Project)
        );
        assert_eq!(
            next(OnboardingStep::Project),
            Some(OnboardingStep::GoodToKnow)
        );
        assert_eq!(next(OnboardingStep::GoodToKnow), None);
        // A step that is not part of the wizard ends it instead of looping.
        assert_eq!(next(OnboardingStep::Shortcuts), None);
        assert_eq!(prev(OnboardingStep::Welcome), None);
        assert_eq!(prev(OnboardingStep::Theme), Some(OnboardingStep::Welcome));
        assert_eq!(
            prev(OnboardingStep::GoodToKnow),
            Some(OnboardingStep::Project)
        );
        assert_eq!(number_in(MAC_STEPS, OnboardingStep::Welcome), 1);
        assert_eq!(number_in(MAC_STEPS, OnboardingStep::GoodToKnow), 8);
    }

    #[test]
    fn linux_asks_for_the_shortcut_style_right_after_the_welcome() {
        let next = |step| next_in(LINUX_STEPS, step);
        let prev = |step| previous_in(LINUX_STEPS, step);
        assert_eq!(
            next(OnboardingStep::Welcome),
            Some(OnboardingStep::Shortcuts)
        );
        assert_eq!(next(OnboardingStep::Shortcuts), Some(OnboardingStep::Theme));
        assert_eq!(
            next(OnboardingStep::Agents),
            Some(OnboardingStep::GitIdentity)
        );
        assert_eq!(
            next(OnboardingStep::GitIdentity),
            Some(OnboardingStep::Extensions)
        );
        assert_eq!(
            next(OnboardingStep::Extensions),
            Some(OnboardingStep::Dictation)
        );
        assert_eq!(
            next(OnboardingStep::Dictation),
            Some(OnboardingStep::Project)
        );
        assert_eq!(
            next(OnboardingStep::Project),
            Some(OnboardingStep::GoodToKnow)
        );
        assert_eq!(next(OnboardingStep::GoodToKnow), None);
        assert_eq!(
            prev(OnboardingStep::Shortcuts),
            Some(OnboardingStep::Welcome)
        );
        assert_eq!(prev(OnboardingStep::Theme), Some(OnboardingStep::Shortcuts));
        assert_eq!(number_in(LINUX_STEPS, OnboardingStep::Shortcuts), 2);
        assert_eq!(number_in(LINUX_STEPS, OnboardingStep::GoodToKnow), 9);
    }

    #[test]
    fn this_platform_uses_its_own_list() {
        let expected = if cfg!(any(target_os = "macos", windows)) {
            MAC_STEPS
        } else {
            LINUX_STEPS
        };
        assert_eq!(steps(), expected);
        assert_eq!(step_count(), expected.len());
        assert_eq!(OnboardingStep::Welcome.number(), 1);
        assert_eq!(OnboardingStep::Welcome.previous(), None);
        assert_eq!(OnboardingStep::GoodToKnow.number(), step_count());
        assert_eq!(OnboardingStep::GoodToKnow.next(), None);
    }
}
