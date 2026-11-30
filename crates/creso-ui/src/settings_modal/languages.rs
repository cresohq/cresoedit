use crate::workspace::CresoWorkspace;
use gpui_kit::component::{Sizable, button::Button};
use gpui_kit::{Context, Div, IntoElement};

impl CresoWorkspace {
    pub(super) fn render_settings_languages(&self, cx: &Context<'_, Self>) -> Div {
        self.render_setting_row(
            "Language extensions",
            "Install and update syntax highlighting in Extensions",
            Button::new("settings-open-language-extensions")
                .small()
                .label("Open Extensions")
                .on_click(cx.listener(|ws, _, window, cx| ws.open_language_extensions(window, cx)))
                .into_any_element(),
            cx,
        )
    }
}
