use super::section::{SettingsSection, settings_page};
use crate::workspace::CresoWorkspace;
use creso_core::LogLevel;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{Context, Div, ParentElement, Styled, div};

impl CresoWorkspace {
    pub(super) fn render_settings_application(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let mut diagnostics = SettingsSection::new("Diagnostics", query, &[]);
        diagnostics.row(
            "Log level",
            &["logging", "debug", "trace", "verbosity"],
            |label| self.render_log_level_row(label, cx),
        );

        settings_page([
            #[cfg(target_os = "macos")]
            self.render_settings_updates_section(query, cx),
            diagnostics.finish(cx.theme().muted_foreground),
        ])
    }

    fn render_log_level_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let current = self.config.log_level;
        let choices = [
            (LogLevel::Error, "settings-log-level-error", "Error"),
            (LogLevel::Warn, "settings-log-level-warn", "Warn"),
            (LogLevel::Info, "settings-log-level-info", "Info"),
            (LogLevel::Debug, "settings-log-level-debug", "Debug"),
            (LogLevel::Trace, "settings-log-level-trace", "Trace"),
        ]
        .into_iter()
        .fold(
            div().flex().flex_row().gap_1(),
            |row, (level, id, label)| {
                row.child(Self::render_pill_choice(
                    id,
                    label,
                    current == level,
                    cx,
                    move |this, _, cx| {
                        this.set_log_level(level, cx);
                    },
                ))
            },
        );
        self.render_setting_row(
            label,
            "Choose the detail recorded in logs. Changes apply on restart.",
            choices,
            cx,
        )
    }
}
