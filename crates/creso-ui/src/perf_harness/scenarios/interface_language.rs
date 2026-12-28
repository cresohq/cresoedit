//! Switching the interface language in Settings, with the pseudo language of debug builds, and in
//! the setup; checks the texts, not render counts.

use creso_i18n::Language;
use creso_kit::TestAppContext;

use super::super::fixture::{Harness, OpenFile};
use crate::modals::ActiveModal;

fn menu_names(cx: &TestAppContext) -> Vec<String> {
    let menus = cx.read(creso_kit::App::get_menus).unwrap_or_default();
    menus.iter().map(|menu| menu.name.to_string()).collect()
}

/// The placeholder of the chat's message box, which lives as long as its window.
fn message_placeholder(harness: &Harness, cx: &TestAppContext) -> String {
    harness.read_workspace(cx, |workspace, cx| {
        let input = workspace.chat().agent_state(cx).prompt_input.read(cx);
        input.presentation().placeholder().to_string()
    })
}

fn choose(harness: &Harness, cx: &TestAppContext, language: Language) {
    harness.update_workspace(cx, |workspace, _, cx| {
        workspace.set_interface_language(language, cx);
    });
    cx.run_until_parked();
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn choosing_a_language_changes_menus_and_the_setting(cx: &TestAppContext) {
    let harness = Harness::boot("interface_language", OpenFile::Main, cx);
    let english = menu_names(cx);
    assert!(english.iter().any(|name| name == "File"), "{english:?}");

    let english_message = message_placeholder(&harness, cx);
    let pseudo = Language::from_code("en-XA").unwrap_or_default();
    choose(&harness, cx, pseudo);
    assert_eq!(Language::active(), pseudo);
    assert!(menu_names(cx).iter().any(|name| name == "[Fílé]"));
    assert!(message_placeholder(&harness, cx).starts_with('['));
    let saved = harness.read_workspace(cx, |workspace, _| workspace.config.language.clone());
    assert_eq!(saved, "en-XA");

    // The other scenarios of this process expect English.
    choose(&harness, cx, Language::default());
    assert_eq!(menu_names(cx), english);
    assert_eq!(message_placeholder(&harness, cx), english_message);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_setup_changes_the_language_at_once(cx: &TestAppContext) {
    let harness = Harness::boot_with(
        "setup_language",
        OpenFile::Main,
        |config| config.onboarding_completed = false,
        cx,
    );
    let english_message = message_placeholder(&harness, cx);

    harness.click(cx, "pill-zh-CN");
    assert_eq!(Language::active().code(), "zh-CN");
    assert_ne!(message_placeholder(&harness, cx), english_message);
    let (saved, setup_open) = harness.read_workspace(cx, |workspace, _| {
        let open = matches!(workspace.modal.active, Some(ActiveModal::Onboarding(_)));
        (workspace.config.language.clone(), open)
    });
    assert_eq!(saved, "zh-CN");
    assert!(setup_open);

    // The other scenarios of this process expect English.
    harness.click(cx, "pill-en");
    assert_eq!(Language::active(), Language::default());
    assert_eq!(message_placeholder(&harness, cx), english_message);
}
