//! A finished reply offers voice setup even before reading aloud is enabled.

use creso_kit::{Modifiers, TestAppContext, VisualTestContext};

use super::super::fixture::{Harness, OpenFile};
use crate::settings_modal::SettingsCategory;

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn speaker_opens_speech_settings_without_enabling_reading(cx: &TestAppContext) {
    let harness = Harness::boot("chat_read_aloud", OpenFile::Main, cx);
    harness.update_workspace(cx, |ws, _, cx| {
        assert!(!ws.config.read_aloud);
        ws.agent_panel.update(cx, |panel, cx| {
            assert!(panel.add_idle_chats_for_perf(1, cx));
            panel.add_replies_to_chats_for_perf(1, cx);
        });
    });
    let mut window = VisualTestContext::from_window(harness.window, cx);
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    let speaker = window.debug_bounds("read-aloud-btn");
    assert!(speaker.is_some(), "the finished reply has no speaker");
    window.simulate_click(speaker.unwrap_or_default().center(), Modifiers::default());
    window.run_until_parked();
    harness.read_workspace(cx, |ws, _| {
        let settings = ws.modal.settings();
        assert_eq!(settings.map(|s| s.category), Some(SettingsCategory::Speech));
        assert!(
            settings
                .and_then(|s| s.voice_scroll.as_ref())
                .is_some_and(|scroll| {
                    scroll.bounds().size.height > creso_kit::px(0.)
                        && scroll.offset().y == -scroll.max_offset().y
                }),
            "the voice section is out of view"
        );
        assert!(!ws.config.read_aloud);
    });
}
