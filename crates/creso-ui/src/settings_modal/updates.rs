use super::settings_query_matches;
use crate::workspace::CresoWorkspace;
use creso_core::APP_VERSION;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{Context, Div, ParentElement, Styled, div};

impl CresoWorkspace {
    pub(super) fn render_settings_updates_section(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let muted = cx.theme().muted_foreground;
        let show_version = settings_query_matches(
            query,
            &["updates", "update", "version", "release", "cresoedit"],
        );
        let show_auto = settings_query_matches(
            query,
            &["updates", "update", "auto", "automatic", "check", "sparkle"],
        );
        let show_actions = settings_query_matches(
            query,
            &[
                "updates", "update", "check", "install", "relaunch", "download",
            ],
        );

        let mut section = div().flex().flex_col().gap_2();
        if query.is_empty() {
            section = section.child(div().text_xs().text_color(muted).child("UPDATES"));
        }

        if show_version {
            section = section.child(
                self.render_setting_row(
                    "Current version",
                    "Installed CresoEdit build",
                    div()
                        .text_xs()
                        .text_color(cx.theme().foreground)
                        .child(APP_VERSION),
                    cx,
                ),
            );
        }

        if show_auto {
            let auto = self.config.auto_check_updates;
            section = section.child(self.render_setting_row(
                "Check for updates automatically",
                "Probe shortly after launch, then every 4 hours while open",
                Self::render_pill_choice(
                    "settings-auto-check-updates",
                    if auto { "On" } else { "Off" },
                    auto,
                    cx,
                    |this, _, cx| this.toggle_auto_check_updates(cx),
                ),
                cx,
            ));
        }

        if show_actions {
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

            section = section.child(self.render_setting_row("Update status", status, actions, cx));
        }

        section
    }
}
