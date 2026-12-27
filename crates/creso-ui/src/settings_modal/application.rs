use super::controls::button_group;
use super::section::{SettingsSection, settings_page};
use crate::workspace::CresoWorkspace;
use creso_core::LogLevel;
use creso_core::keep_awake::KeepAwakeMode;
use creso_i18n::Language;
use gpui_kit::component::{ActiveTheme, Sizable, button::Button};
use gpui_kit::{ClipboardItem, Context, Div, ParentElement, Styled};

#[cfg(not(target_os = "linux"))]
const KEEP_AWAKE_INFO: creso_i18n::Key =
    tr_key!("settings.application.stops_the_computer_from_going_to_2");
#[cfg(target_os = "linux")]
const KEEP_AWAKE_INFO: creso_i18n::Key =
    tr_key!("settings.application.stops_the_computer_from_going_to");

impl CresoWorkspace {
    pub(super) fn render_settings_application(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let mut diagnostics = SettingsSection::new(
            tr_key!("settings.application.diagnostics"),
            query,
            &["bug", "report", "issue", "feedback", "crash", "logs"],
        );
        diagnostics.row(
            tr_key!("settings.application.log_level"),
            &["logging", "debug", "trace", "verbosity"],
            |label| self.render_log_level_row(label, cx),
        );
        diagnostics.row(
            tr_key!("settings.application.report_a_bug_2"),
            &["github", "issue", "feedback", "crash", "help"],
            |label| {
                self.render_setting_row(
                    label,
                    tr!("settings.application.write_a_report_optionally_add_local"),
                    Button::new("settings-report-bug")
                        .small()
                        .label(tr!("settings.application.report_a_bug"))
                        .on_click(cx.listener(|_, _, window, cx| {
                            crate::bug_report::open(false, window, cx);
                        })),
                    cx,
                )
            },
        );

        settings_page([
            self.render_settings_language_section(query, cx),
            self.render_settings_updates_section(query, cx),
            self.render_settings_terminal_command_section(query, cx),
            self.render_settings_config_share_section(query, cx),
            self.render_settings_power_section(query, cx),
            diagnostics.finish(cx.theme().muted_foreground),
        ])
    }

    /// Hidden while the interface has one language only.
    fn render_settings_language_section(&self, query: &str, cx: &Context<'_, Self>) -> Option<Div> {
        if Language::all().len() < 2 {
            return None;
        }
        let mut section = SettingsSection::new(
            tr_key!("settings.application.language"),
            query,
            &["language", "locale", "translation", "interface"],
        );
        section.row(
            tr_key!("settings.shared.interface_language"),
            &["language", "locale", "translation", "english"],
            |label| {
                self.render_setting_row(
                    label,
                    tr!("settings.application.the_language_of_menus_buttons_and"),
                    Self::render_language_choices(cx),
                    cx,
                )
            },
        );
        section.finish(cx.theme().muted_foreground)
    }

    /// One button per interface language, for Settings and the setup wizard.
    pub(crate) fn render_language_choices(cx: &Context<'_, Self>) -> Div {
        let active = Language::active();
        Language::all().fold(button_group().flex_wrap(), |row, language| {
            row.child(Self::render_pill_choice(
                language.code(),
                language.name(),
                active == language,
                cx,
                move |this, _, cx| this.set_interface_language(language, cx),
            ))
        })
    }

    pub(crate) fn set_interface_language(
        &mut self,
        language: Language,
        cx: &mut Context<'_, Self>,
    ) {
        language.code().clone_into(&mut self.config.language);
        crate::interface_language::apply(language.code(), cx);
        self.persist_config_async(cx);
        cx.notify();
    }

    fn render_settings_power_section(&self, query: &str, cx: &Context<'_, Self>) -> Option<Div> {
        let mut section = SettingsSection::new(
            tr_key!("settings.application.power"),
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
            tr_key!("settings.shared.keep_computer_awake"),
            &["sleep", "idle", "overnight", "lid", "companion", "phone"],
            |label| self.render_keep_awake_row(label, cx),
        );
        section.finish(cx.theme().muted_foreground)
    }

    fn render_keep_awake_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let current = self.config.keep_awake;
        let choices = [
            (
                KeepAwakeMode::Off,
                "settings-keep-awake-off",
                tr!("settings.shared.off"),
            ),
            (
                KeepAwakeMode::Agents,
                "settings-keep-awake-agents",
                tr!("settings.application.while_agents_or_creso_pilot_work_2"),
            ),
            (
                KeepAwakeMode::AgentsAndRemote,
                "settings-keep-awake-remote",
                tr!("settings.application.while_agents_or_creso_pilot_work"),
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
        self.render_setting_row(label, KEEP_AWAKE_INFO.text(), choices, cx)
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
            tr_key!("settings.application.terminal_command"),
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
            tr_key!("settings.application.cresoedit_command"),
            &[
                "install",
                "uninstall",
                "usr local bin",
                "open from terminal",
            ],
            |label| {
                let actions = button_group()
                    .items_center()
                    .child(Self::render_step_button(
                        "settings-install-shell-command",
                        tr!("settings.shared.install"),
                        cx,
                        |_, _, cx| crate::shell_command::install(cx),
                    ))
                    .child(Self::render_step_button(
                        "settings-uninstall-shell-command",
                        tr!("settings.application.uninstall"),
                        cx,
                        |_, _, cx| crate::shell_command::uninstall(cx),
                    ));
                self.render_setting_row(
                    label,
                    tr!("settings.application.open_files_and_folders_from_the"),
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
            tr_key!("settings.application.config"),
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
            tr_key!("settings.application.copy_settings"),
            &["shareable", "all", "don't share", "paste"],
            |label| {
                let actions = button_group()
                    .items_center()
                    .child(Self::render_step_button(
                        "settings-copy-shareable-config",
                        tr!("settings.application.copy_shareable"),
                        cx,
                        |this, _, cx| this.copy_shareable_config(cx),
                    ))
                    .child(Self::render_step_button(
                        "settings-copy-all-config",
                        tr!("settings.application.copy_all"),
                        cx,
                        |this, _, cx| this.copy_all_config(cx),
                    ));
                self.render_setting_row(
                    label,
                    tr!("settings.application.shareable_omits_git_identities"),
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
                self.set_info(tr!(
                    "settings.application.copied_shareable_settings_to_clipboard"
                ));
            }
            Err(err) => self.set_error(tr!(
                "settings.application.could_not_copy_shareable_settings",
                err
            )),
        }
        cx.notify();
    }

    fn copy_all_config(&mut self, cx: &mut Context<'_, Self>) {
        match self.config.render_toml() {
            Ok(toml) => {
                cx.write_to_clipboard(ClipboardItem::new_string(toml));
                self.set_info(tr!("settings.application.copied_all_settings_to_clipboard"));
            }
            Err(err) => self.set_error(tr!("settings.application.could_not_copy_settings", err)),
        }
        cx.notify();
    }

    fn render_log_level_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let current = self.config.log_level;
        let choices = [
            (
                LogLevel::Error,
                "settings-log-level-error",
                tr!("settings.application.error"),
            ),
            (
                LogLevel::Warn,
                "settings-log-level-warn",
                tr!("settings.application.warn"),
            ),
            (
                LogLevel::Info,
                "settings-log-level-info",
                tr!("settings.application.info"),
            ),
            (
                LogLevel::Debug,
                "settings-log-level-debug",
                tr!("settings.application.debug"),
            ),
            (
                LogLevel::Trace,
                "settings-log-level-trace",
                tr!("settings.application.trace"),
            ),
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
            tr!("settings.application.choose_the_detail_recorded_in_logs"),
            choices,
            cx,
        )
    }
}
