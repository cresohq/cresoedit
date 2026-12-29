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
    /// Optional speaker button on replies, and the download of its voice.
    ReadAloud,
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
    OnboardingStep::ReadAloud,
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
    OnboardingStep::ReadAloud,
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
mod tests;
