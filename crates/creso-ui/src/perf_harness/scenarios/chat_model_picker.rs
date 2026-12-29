//! The model picker of a chat that is not connected, while its agent's CLI is not installed.

use creso_kit::{TestAppContext, VisualTestContext};

use super::super::fixture::{Harness, OpenFile};

const EMPTY_LIST: &str = "agent-option-picker-empty";

/// Opening it ended the app: the picker updated the workspace inside its own update (#762).
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_model_picker_opens_without_known_models(cx: &TestAppContext) {
    let harness = Harness::boot("the_model_picker_opens", OpenFile::Main, cx);
    harness.update_workspace(cx, |ws, _, cx| {
        ws.agent_panel
            .update(cx, |panel, cx| panel.add_idle_chats_for_perf(1, cx));
    });
    harness.click(cx, "chat-option-model");

    let mut window = VisualTestContext::from_window(harness.window, cx);
    assert!(
        window.debug_bounds(EMPTY_LIST).is_some(),
        "the picker does not say that no models are known"
    );
}
