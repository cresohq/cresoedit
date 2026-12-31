//! The steps of the first-run wizard and their order.

/// Steps shown by the first-run setup wizard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OnboardingStep {
    Welcome,
    Theme,
    Agents,
    GitIdentity,
    Extensions,
    /// Optional download of a Whisper model for dictation.
    Dictation,
    /// Optional speaker button on replies, and the download of its voice.
    ReadAloud,
    Remote,
    Project,
    GoodToKnow,
}

const STEPS: &[OnboardingStep] = &[
    OnboardingStep::Welcome,
    OnboardingStep::Theme,
    OnboardingStep::Agents,
    OnboardingStep::GitIdentity,
    OnboardingStep::Extensions,
    OnboardingStep::Dictation,
    OnboardingStep::ReadAloud,
    OnboardingStep::Remote,
    OnboardingStep::Project,
    OnboardingStep::GoodToKnow,
];

/// Total number of wizard steps (for the step indicator).
pub(crate) const fn step_count() -> usize {
    STEPS.len()
}

impl OnboardingStep {
    /// Returns the next step, or `None` when the wizard is finished.
    pub(crate) fn next(self) -> Option<Self> {
        next_in(STEPS, self)
    }

    /// Returns the previous step, or `None` on the first step.
    pub(crate) fn previous(self) -> Option<Self> {
        previous_in(STEPS, self)
    }

    /// 1-based index for the step indicator.
    pub(crate) fn number(self) -> usize {
        number_in(STEPS, self)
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
