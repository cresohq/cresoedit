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
        Some(OnboardingStep::ReadAloud)
    );
    assert_eq!(
        next(OnboardingStep::ReadAloud),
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
    assert_eq!(number_in(MAC_STEPS, OnboardingStep::GoodToKnow), 9);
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
        Some(OnboardingStep::ReadAloud)
    );
    assert_eq!(
        next(OnboardingStep::ReadAloud),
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
    assert_eq!(number_in(LINUX_STEPS, OnboardingStep::GoodToKnow), 10);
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
