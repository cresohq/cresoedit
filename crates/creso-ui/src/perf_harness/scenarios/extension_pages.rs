//! Settings → Extensions and Settings → Languages, clicked through with a real development
//! folder and without the online catalog.
//!
//! These check state, not renders, so they have no baseline entry.

use creso_kit::{TestAppContext, VisualTestContext};

use super::super::fixture::{Harness, OpenFile};
use super::extension_fixture::{Extension, Fixture, wait};
use crate::workspace::{extension_pages, installed_addons};

const ROW: &str = "extension-row-example.text-tools";
const SWITCH: &str = "extension-switch-example.text-tools";

fn shows(harness: &Harness, cx: &TestAppContext, selector: &'static str) -> bool {
    let mut window_cx = VisualTestContext::from_window(harness.window, cx);
    window_cx.update(|window, _| window.refresh());
    window_cx.run_until_parked();
    window_cx.debug_bounds(selector).is_some()
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn an_extension_is_found_opened_and_turned_off_in_settings(cx: &TestAppContext) {
    let _fixture = Fixture::install(&[Extension::TextTools]);
    let harness = Harness::boot("extension_pages", OpenFile::Main, cx);
    let enabled = |cx: &TestAppContext| {
        harness.read_workspace(cx, |ws, _| {
            installed_addons(ws)
                .and_then(|addons| {
                    addons
                        .iter()
                        .find(|a| a.manifest.id == "example.text-tools")
                })
                .map(|addon| addon.enabled)
        })
    };
    wait(cx, "the extension", || enabled(cx) == Some(true));
    harness.update_workspace(cx, |ws, window, cx| {
        extension_pages::work_offline(ws);
        extension_pages::show_extensions(ws, "", window, cx);
    });
    assert!(shows(&harness, cx, ROW), "Installed does not list it");

    harness.click(cx, "extensions-tab-discover");
    assert!(!shows(&harness, cx, ROW), "Discover lists an installed one");
    harness.update_workspace(cx, |ws, window, cx| {
        extension_pages::show_extensions(ws, "id:example.text-tools", window, cx);
    });
    assert!(shows(&harness, cx, ROW), "the search misses installed ones");

    // The switch does not open the details; the row does.
    harness.click(cx, SWITCH);
    wait(cx, "the change", || enabled(cx) == Some(false));
    assert!(!shows(&harness, cx, "extension-details-back"));
    harness.click(cx, ROW);
    assert!(shows(&harness, cx, "extension-details-back"));
    assert!(
        !shows(&harness, cx, ROW),
        "the list stays under the details"
    );
    harness.click(cx, SWITCH);
    wait(cx, "the change", || enabled(cx) == Some(true));
    harness.click(cx, "extension-details-back");
    assert!(shows(&harness, cx, ROW), "back does not lead to the list");
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn languages_are_found_by_file_type(cx: &TestAppContext) {
    let harness = Harness::boot("language_pages", OpenFile::Main, cx);
    harness.update_workspace(cx, |ws, window, cx| {
        extension_pages::work_offline(ws);
        extension_pages::show_language(ws, ".py", window, cx);
    });
    assert!(shows(&harness, cx, "language-row-python"));
    assert!(!shows(&harness, cx, "language-row-rust"));
}
