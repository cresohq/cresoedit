use super::section::SettingsSection;
use crate::workspace::CresoWorkspace;
use creso_core::APP_VERSION;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{Context, Div, ParentElement, Styled, div};

impl CresoWorkspace {
    pub(super) fn render_settings_updates_section(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let mut section = SettingsSection::new("Updates", query, &["update", "sparkle"]);
        section.row("Current version", &["release", "cresoedit"], |label| {
            self.render_setting_row(
                label,
                "Installed CresoEdit build",
                div()
                    .text_xs()
                    .text_color(cx.theme().foreground)
                    .child(APP_VERSION),
                cx,
            )
        });

        section.row(
            "Check for updates automatically",
            &["auto check", "automatic updates"],
            |label| {
                let auto = self.config.auto_check_updates;
                self.render_setting_row(
                    label,
                    "Probe shortly after launch, then every 4 hours while open",
                    Self::render_pill_choice(
                        "settings-auto-check-updates",
                        if auto { "On" } else { "Off" },
                        auto,
                        cx,
                        |this, _, cx| this.toggle_auto_check_updates(cx),
                    ),
                    cx,
                )
            },
        );

        section.row(
            "Update status",
            &[
                "check now",
                "check for updates",
                "install",
                "relaunch",
                "download",
            ],
            |label| {
                let phase = cx.global::<crate::updater::UpdateState>().phase.clone();
                let status = match &phase {
                    crate::updater::UpdatePhase::Idle => "Ready to check",
                    crate::updater::UpdatePhase::Checking => "Checking…",
                    crate::updater::UpdatePhase::Available => "Update available",
                    crate::updater::UpdatePhase::Installing => "Installing…",
                    crate::updater::UpdatePhase::UpToDate => "You are up to date",
                    crate::updater::UpdatePhase::Failed(message) => message.as_str(),
                };
                let busy = matches!(
                    phase,
                    crate::updater::UpdatePhase::Checking | crate::updater::UpdatePhase::Installing
                );
                let available = matches!(phase, crate::updater::UpdatePhase::Available);

                let mut actions = div().flex().flex_row().items_center().gap_1();
                if !busy {
                    actions = actions.child(Self::render_step_button(
                        "settings-check-updates",
                        "Check Now",
                        cx,
                        |_, _, cx| crate::updater::check_now(cx),
                    ));
                }
                if available && !busy {
                    actions = actions.child(Self::render_step_button(
                        "settings-install-relaunch",
                        "Install and Relaunch",
                        cx,
                        |_, _, cx| crate::updater::install_and_relaunch(cx),
                    ));
                }

                self.render_setting_row(label, status, actions, cx)
            },
        );

        section.finish(cx.theme().muted_foreground)
    }
}
