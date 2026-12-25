use super::controls::button_group;
use super::section::{SettingsSection, settings_page};
use crate::workspace::CresoWorkspace;
use creso_core::LogLevel;
use creso_core::keep_awake::KeepAwakeMode;
use gpui_kit::component::{ActiveTheme, Sizable, button::Button};
use gpui_kit::{ClipboardItem, Context, Div, ParentElement, Styled};

#[cfg(not(target_os = "linux"))]
const KEEP_AWAKE_INFO: &str = "Stops the computer from going to sleep on its own. Needs external power; on battery it sleeps as usual. The display still turns off, and a closed laptop without an external display still sleeps.";
#[cfg(target_os = "linux")]
const KEEP_AWAKE_INFO: &str = "Stops the computer from going to sleep on its own, if the desktop supports it (KDE Plasma, Xfce, systemd-logind). Needs external power; on battery it sleeps as usual. A closed laptop without an external display still sleeps.";

impl CresoWorkspace {
    pub(super) fn render_settings_application(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let mut diagnostics = SettingsSection::new(
            "Diagnostics",
            query,
            &["bug", "report", "issue", "feedback", "crash", "logs"],
        );
        diagnostics.row(
            "Log level",
            &["logging", "debug", "trace", "verbosity"],
            |label| self.render_log_level_row(label, cx),
        );
        diagnostics.row(
            "Report a bug",
            &["github", "issue", "feedback", "crash", "help"],
            |label| {
                self.render_setting_row(
                    label,
                    "Write a report, optionally add local diagnostics, then paste it into GitHub.",
                    Button::new("settings-report-bug")
                        .small()
                        .label("Report a Bug…")
                        .on_click(cx.listener(|_, _, window, cx| {
                            crate::bug_report::open(false, window, cx);
                        })),
                    cx,
                )
            },
        );

        settings_page([
            self.render_settings_updates_section(query, cx),
            self.render_settings_terminal_command_section(query, cx),
            self.render_settings_config_share_section(query, cx),
            self.render_settings_power_section(query, cx),
            diagnostics.finish(cx.theme().muted_foreground),
        ])
    }

    fn render_settings_power_section(&self, query: &str, cx: &Context<'_, Self>) -> Option<Div> {
        let mut section = SettingsSection::new(
            "Power",
            query,
            &[
                "energy",
                "sleep",
                "battery",
                "caffeinate",
                "standby",
                "remote",
            ],
        );
        section.row(
            "Keep computer awake",
            &["sleep", "idle", "overnight", "lid", "companion", "phone"],
            |label| self.render_keep_awake_row(label, cx),
        );
        section.finish(cx.theme().muted_foreground)
    }

    fn render_keep_awake_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let current = self.config.keep_awake;
        let choices = [
            (KeepAwakeMode::Off, "settings-keep-awake-off", "Off"),
            (
                KeepAwakeMode::Agents,
                "settings-keep-awake-agents",
                "While agents or Creso Pilot work",
            ),
            (
                KeepAwakeMode::AgentsAndRemote,
                "settings-keep-awake-remote",
                "While agents or Creso Pilot work, or Remote Companion is on",
            ),
        ]
        .into_iter()
        .fold(button_group().flex_wrap(), |row, (mode, id, label)| {
            row.child(Self::render_pill_choice(
                id,
                label,
                current == mode,
                cx,
                move |this, _, cx| this.set_keep_awake(mode, cx),
            ))
        });
        self.render_setting_row(label, KEEP_AWAKE_INFO, choices, cx)
    }

    fn set_keep_awake(&mut self, mode: KeepAwakeMode, cx: &mut Context<'_, Self>) {
        self.config.keep_awake = mode;
        self.persist_config_async(cx);
        cx.notify();
    }

    /// macOS: installs or removes the `cresoedit` command (see [`crate::shell_command`]). The
    /// buttons do nothing until clicked; the page reads no file to show a state.
    fn render_settings_terminal_command_section(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        let mut section = SettingsSection::new(
            "Terminal Command",
            query,
            &[
                "cli",
                "shell",
                "path",
                "cresoedit",
                "terminal",
                "command line",
            ],
        );
        section.row(
            "\"cresoedit\" command",
            &["install", "uninstall", "usr local bin", "open from terminal"],
            |label| {
                let actions = button_group()
                    .items_center()
                    .child(Self::render_step_button(
                        "settings-install-shell-command",
                        "Install…",
                        cx,
                        |_, _, cx| crate::shell_command::install(cx),
                    ))
                    .child(Self::render_step_button(
                        "settings-uninstall-shell-command",
                        "Uninstall…",
                        cx,
                        |_, _, cx| crate::shell_command::uninstall(cx),
                    ));
                self.render_setting_row(
                    label,
                    "Open files and folders from the Terminal with \"cresoedit .\" or \"cresoedit <path>\". Installs into /usr/local/bin and asks for your password.",
                    actions,
                    cx,
                )
            },
        );
        section.finish(cx.theme().muted_foreground)
    }

    fn render_settings_config_share_section(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let mut section = SettingsSection::new(
            "Config",
            query,
            &[
                "share",
                "copy",
                "toml",
                "settings",
                "export",
                "clipboard",
                "config",
            ],
        );
        section.row(
            "Copy settings",
            &["shareable", "all", "don't share", "paste"],
            |label| {
                let actions = button_group()
                    .items_center()
                    .child(Self::render_step_button(
                        "settings-copy-shareable-config",
                        "Copy shareable",
                        cx,
                        |this, _, cx| this.copy_shareable_config(cx),
                    ))
                    .child(Self::render_step_button(
                        "settings-copy-all-config",
                        "Copy all",
                        cx,
                        |this, _, cx| this.copy_all_config(cx),
                    ));
                self.render_setting_row(
                    label,
                    "Shareable omits Git identities, absolute paths, remote, and window layout.",
                    actions,
                    cx,
                )
            },
        );
        section.finish(cx.theme().muted_foreground)
    }

    fn copy_shareable_config(&mut self, cx: &mut Context<'_, Self>) {
        match self.config.render_shareable_toml() {
            Ok(toml) => {
                cx.write_to_clipboard(ClipboardItem::new_string(toml));
                self.set_info("Copied shareable settings to clipboard.");
            }
            Err(err) => self.set_error(format!("Could not copy shareable settings: {err}")),
        }
        cx.notify();
    }

    fn copy_all_config(&mut self, cx: &mut Context<'_, Self>) {
        match self.config.render_toml() {
            Ok(toml) => {
                cx.write_to_clipboard(ClipboardItem::new_string(toml));
                self.set_info("Copied all settings to clipboard.");
            }
            Err(err) => self.set_error(format!("Could not copy settings: {err}")),
        }
        cx.notify();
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
        .fold(button_group(), |row, (level, id, label)| {
            row.child(Self::render_pill_choice(
                id,
                label,
                current == level,
                cx,
                move |this, _, cx| {
                    this.set_log_level(level, cx);
                },
            ))
        });
        self.render_setting_row(
            label,
            "Choose the detail recorded in logs. Changes apply on restart.",
            choices,
            cx,
        )
    }
}
