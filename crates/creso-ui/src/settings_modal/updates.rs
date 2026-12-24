use super::controls::button_group;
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
                    if cfg!(target_os = "macos") {
                        "Probe shortly after launch, then every hour while open"
                    } else {
                        "Look for a new release once a day, in the background"
                    },
                    Self::render_switch(
                        "settings-auto-check-updates",
                        label,
                        auto,
                        cx,
                        |this, _, cx| this.toggle_auto_check_updates(cx),
                    ),
                    cx,
                )
            },
        );

        section.row(
            "Update agent CLIs automatically",
            &[
                "agent",
                "provider",
                "cli",
                "claude",
                "codex",
                "models",
                "automatic updates",
            ],
            |label| self.render_auto_update_agent_clis_row(label, cx),
        );

        section.row(
            "Update status",
            &[
                "check now",
                "check for updates",
                "install",
                "relaunch",
                "restart",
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
                    crate::updater::UpdatePhase::Unavailable => {
                        "Not available for Windows yet: new versions are on the release page"
                    }
                    crate::updater::UpdatePhase::Failed(message) => message.as_str(),
                    crate::updater::UpdatePhase::RestartRequired => "Restart to finish the update",
                    crate::updater::UpdatePhase::InstallerReady => "Update downloaded",
                };
                let busy = matches!(
                    phase,
                    crate::updater::UpdatePhase::Checking | crate::updater::UpdatePhase::Installing
                );
                let pending = crate::updater::pending_action(cx);

                let mut actions = button_group().items_center();
                if !busy {
                    actions = actions.child(Self::render_step_button(
                        "settings-check-updates",
                        "Check Now",
                        cx,
                        |_, _, cx| crate::updater::check_now(cx),
                    ));
                }
                if let Some((label, action)) = pending.filter(|_| !busy) {
                    actions = actions.child(Self::render_step_button(
                        "settings-install-relaunch",
                        label,
                        cx,
                        move |_, _, cx| crate::updater::run_action(action, cx),
                    ));
                }

                self.render_setting_row(label, status, actions, cx)
            },
        );

        section.finish(cx.theme().muted_foreground)
    }

    fn render_auto_update_agent_clis_row(
        &self,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        self.render_setting_row(
            label,
            "Install new versions of Claude Code, Codex, and the other agent CLIs as soon as \
             they come out (checked every four hours)",
            Self::render_switch(
                "settings-auto-update-agent-clis",
                label,
                self.config.auto_update_agent_clis,
                cx,
                |this, _, cx| this.toggle_auto_update_agent_clis(cx),
            ),
            cx,
        )
    }
}
