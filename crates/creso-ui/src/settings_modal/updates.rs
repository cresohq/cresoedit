use super::controls::button_group;
use super::section::SettingsSection;
use crate::updater::UpdatePhase;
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
        let mut section = SettingsSection::new(
            tr_key!("settings.shared.updates"),
            query,
            &["update", "sparkle"],
        );
        section.row(
            tr_key!("settings.updates.current_version"),
            &["release", "cresoedit"],
            |label| {
                self.render_setting_row(
                    label,
                    tr!("settings.updates.installed_cresoedit_build"),
                    div()
                        .text_xs()
                        .text_color(cx.theme().foreground)
                        .child(APP_VERSION),
                    cx,
                )
            },
        );

        section.row(
            tr_key!("settings.shared.check_for_updates_automatically"),
            &["auto check", "automatic updates"],
            |label| {
                let auto = self.config.auto_check_updates;
                self.render_setting_row(
                    label,
                    if cfg!(target_os = "macos") {
                        tr!("settings.updates.probe_shortly_after_launch_then_every")
                    } else {
                        tr!("settings.updates.look_for_a_new_release_once")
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
            tr_key!("settings.shared.update_agent_clis_automatically"),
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
            tr_key!("settings.updates.update_status"),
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
                let status = phase_text(&phase);
                let busy = matches!(phase, UpdatePhase::Checking | UpdatePhase::Installing);
                let pending = crate::updater::pending_action(cx);

                let mut actions = button_group().items_center();
                if !busy {
                    actions = actions.child(Self::render_step_button(
                        "settings-check-updates",
                        tr!("settings.updates.check_now"),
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
            tr!("settings.updates.install_new_versions_of_claude_code"),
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

fn phase_text(phase: &UpdatePhase) -> &str {
    match phase {
        UpdatePhase::Idle => tr!("settings.updates.ready_to_check"),
        UpdatePhase::Checking => tr!("settings.shared.checking"),
        UpdatePhase::Available => {
            tr!("settings.updates.update_available")
        }
        UpdatePhase::Installing => tr!("settings.updates.installing"),
        UpdatePhase::UpToDate => {
            tr!("settings.updates.you_are_up_to_date")
        }
        UpdatePhase::Unavailable => {
            tr!("settings.updates.not_available_for_windows_yet_new")
        }
        UpdatePhase::Failed(message) => message.as_str(),
        UpdatePhase::RestartRequired => {
            tr!("settings.updates.restart_to_finish_the_update")
        }
        UpdatePhase::InstallerReady => {
            tr!("settings.updates.update_downloaded")
        }
    }
}
