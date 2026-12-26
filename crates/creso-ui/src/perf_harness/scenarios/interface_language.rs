//! Switching the interface language in Settings, with the pseudo language of debug builds; checks
//! the texts, not render counts.

use creso_i18n::Language;
use gpui_kit::TestAppContext;

use super::super::fixture::{Harness, OpenFile};

fn menu_names(cx: &TestAppContext) -> Vec<String> {
    let menus = cx.read(gpui_kit::App::get_menus).unwrap_or_default();
    menus.iter().map(|menu| menu.name.to_string()).collect()
}

fn choose(harness: &Harness, cx: &TestAppContext, language: Language) {
    harness.update_workspace(cx, |workspace, _, cx| {
        workspace.set_interface_language(language, cx);
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn choosing_a_language_changes_menus_and_the_setting(cx: &TestAppContext) {
    let harness = Harness::boot("interface_language", OpenFile::Main, cx);
    let english = menu_names(cx);
    assert!(english.iter().any(|name| name == "File"), "{english:?}");

    let pseudo = Language::from_code("en-XA").unwrap_or_default();
    choose(&harness, cx, pseudo);
    assert_eq!(Language::active(), pseudo);
    assert!(menu_names(cx).iter().any(|name| name == "[Fílé]"));
    let saved = harness.read_workspace(cx, |workspace, _| workspace.config.language.clone());
    assert_eq!(saved, "en-XA");

    // The other scenarios of this process expect English.
    choose(&harness, cx, Language::default());
    assert_eq!(menu_names(cx), english);
}
