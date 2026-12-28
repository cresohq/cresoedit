//! The TODO Explorer markers field in Settings.

use creso_core::AppConfig;
use creso_kit::component::input::{InputEvent, InputState};
use creso_kit::{AppContext as _, Context, Entity, Subscription, Window};
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;

use crate::workspace::CresoWorkspace;

/// The comma-separated markers field and the subscription that saves what is typed.
pub(crate) fn markers_input(
    ws: &CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> (Entity<InputState>, Subscription) {
    let initial = ws.config.format_todo_markers();
    let input = cx.new(|cx| {
        InputState::new(window, cx)
            .localized_placeholder(|| tr!("app.settings.todo_fixme_hack"), window, cx)
            .default_value(initial)
    });
    let subscription = cx.subscribe_in(
        &input,
        window,
        |ws, state, event: &InputEvent, _window, cx| {
            if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                let next = AppConfig::parse_todo_markers(&state.read(cx).value());
                if ws.config.todo_markers != next {
                    ws.config.todo_markers = next;
                    ws.persist_config_async(cx);
                    cx.notify();
                }
            }
        },
    );
    (input, subscription)
}
