use super::{OnboardingStep, STEPS, next_in, number_in, previous_in};

#[test]
fn steps_advance_and_retreat_in_order() {
    let next = |step| next_in(STEPS, step);
    let prev = |step| previous_in(STEPS, step);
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
        Some(OnboardingStep::ReadAloud)
    );
    assert_eq!(
        next(OnboardingStep::ReadAloud),
        Some(OnboardingStep::Remote)
    );
    assert_eq!(next(OnboardingStep::Remote), Some(OnboardingStep::Project));
    assert_eq!(
        next(OnboardingStep::Project),
        Some(OnboardingStep::GoodToKnow)
    );
    assert_eq!(next(OnboardingStep::GoodToKnow), None);
    assert_eq!(prev(OnboardingStep::Welcome), None);
    assert_eq!(prev(OnboardingStep::Theme), Some(OnboardingStep::Welcome));
    assert_eq!(
        prev(OnboardingStep::GoodToKnow),
        Some(OnboardingStep::Project)
    );
    assert_eq!(number_in(STEPS, OnboardingStep::Welcome), 1);
    assert_eq!(number_in(STEPS, OnboardingStep::GoodToKnow), 10);
}
