//! Settings → Remote tab: toggleable mobile companion server, LAN/reverse-proxy configuration,
//! native GPUI QR-code pairing, and paired-device revocation.

mod devices;
mod firewall;
mod pairing;
mod qr;
mod smart;
mod status;

pub(crate) use self::firewall::{
    RemoteFirewallState, refresh_remote_firewall, remote_firewall_section_visible,
};
pub(crate) use self::smart::{
    build_relay_input as build_smart_connect_input, preselect as preselect_smart_connect,
};

use creso_core::{MIN_REMOTE_PORT, RemoteBindMode};
use creso_kit::component::{
    ActiveTheme, Sizable,
    button::Button,
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu, PopupMenuItem},
};
use creso_kit::{
    AppContext, Context, Div, Entity, IntoElement, ParentElement, Styled, Subscription, Window, div,
};

use self::devices::render_remote_devices_card;
use self::firewall::{REMOTE_SERVER_KEYWORDS, render_remote_firewall_banner};
use self::pairing::render_remote_pairing_card;
use self::status::render_remote_status_banner;
use super::SettingsModalState;
use super::controls::{setting_field, setting_field_with_button};
use super::section::{SettingsSection, settings_page};
use crate::remote_bridge::RemoteService;
use crate::workspace::CresoWorkspace;

/// GitHub setup guide for Remote Companion (LAN, nginx HTTPS, Tailscale Serve).
const REMOTE_GUIDE_URL: &str =
    "https://github.com/cresohq/cresoedit/blob/main/docs/remote-companion.md";

/// How to get the phone app. The website page follows the state of the app stores and shows a
/// QR code on desktop, so an installed `CresoEdit` never shows an outdated link.
const ANDROID_APP_URL: &str = "https://edit.creso.dev/phone/#android";
const IPHONE_APP_URL: &str = "https://edit.creso.dev/phone/#iphone";

impl CresoWorkspace {
    pub(crate) fn build_remote_settings_inputs(
        &self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> (Entity<InputState>, Entity<InputState>, Vec<Subscription>) {
        let initial_port = self.config.remote.port.to_string();
        let initial_url = self.config.remote.public_url.clone();
        let port_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("4789")
                .default_value(initial_port)
        });
        let url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://creso.example.com")
                .default_value(initial_url)
        });
        let port_sub =
            cx.subscribe_in(&port_input, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.apply_remote_inputs(cx);
                }
            });
        let url_sub = cx.subscribe_in(&url_input, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.apply_remote_inputs(cx);
            }
        });
        (port_input, url_input, vec![port_sub, url_sub])
    }

    pub(super) fn render_settings_remote(
        &self,
        settings: &SettingsModalState,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let muted = cx.theme().muted_foreground;
        let status = RemoteService::status(cx);

        let mut server = SettingsSection::new(
            tr_key!("settings.shared.remote_companion"),
            query,
            REMOTE_SERVER_KEYWORDS,
        );
        server.row(
            tr_key!("settings.remote.enable_remote_companion"),
            &["remote server", "mobile", "phone", "toggle"],
            |label| {
                let enabled = self.config.remote.enabled;
                self.render_toggle_row(
                    label,
                    tr!("settings.remote.serve_the_mobile_web_companion_for"),
                    "settings-remote-enabled",
                    enabled,
                    cx,
                    Self::toggle_remote_enabled,
                )
            },
        );
        server.row(
            tr_key!("settings.remote.connect_my_devices"),
            &[
                "automatic",
                "pair",
                "devices",
                "phone",
                "tablet",
                "computers",
            ],
            |label| self.render_connect_devices_row(label, "settings-remote-connect-devices", cx),
        );
        if server.query().is_empty() {
            server.child(render_remote_status_banner(&status, cx));
            if let Some(firewall_banner) = render_remote_firewall_banner(
                &settings.remote_firewall,
                self.config.remote.enabled,
                self.config.remote.bind_mode,
                self.config.remote.port,
                cx,
            ) {
                server.child(firewall_banner);
            }
        }
        let mut pairing = SettingsSection::new(
            tr_key!("settings.remote.pair_a_device"),
            query,
            &["qr", "pair", "code", "phone", "connect", "setup", "guide"],
        );
        pairing.row(
            tr_key!("settings.remote.phone_app"),
            &[
                "android",
                "iphone",
                "ipad",
                "ios",
                "mobile",
                "app store",
                "google play",
                "native",
            ],
            |label| self.render_phone_app_row(label, cx),
        );
        pairing.row(
            tr_key!("settings.remote.connect_a_mobile_device"),
            &["qr code", "pair", "phone"],
            |_| render_remote_pairing_card(&status, cx),
        );

        let devices = RemoteService::list_devices(cx);
        let mut paired = SettingsSection::new(
            tr_key!("settings.remote.paired_devices_2"),
            query,
            &["devices", "revoke", "token", "security"],
        );
        paired.row(
            tr_key!("settings.remote.paired_devices"),
            &["revoke", "disconnect"],
            |_| {
                render_remote_devices_card(
                    devices,
                    matches!(status, creso_remote::RemoteServerStatus::Standby),
                    cx,
                )
            },
        );

        settings_page([
            server.finish(muted),
            creso_remote::SMART_CONNECT
                .then(|| smart::render_section(self, settings, query, cx))
                .flatten(),
            pairing.finish(muted),
            paired.finish(muted),
            self.render_remote_pinned_projects_section(query, cx),
            self.render_remote_network_section(settings, query, cx),
        ])
    }

    /// Says what it means before anything is paired. Settings and setup show the same.
    fn render_connect_devices_row(
        &self,
        label: &'static str,
        id: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        self.render_toggle_row(
            label,
            tr!("settings.remote.connect_my_devices_explained"),
            id,
            self.config.remote.connect_devices,
            cx,
            Self::toggle_remote_connect_devices,
        )
    }

    fn render_phone_app_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        self.render_setting_row(
            label,
            tr!("settings.remote.the_native_app_has_everything_the"),
            div()
                .flex()
                .gap_1p5()
                .child(
                    Button::new("settings-remote-android-app")
                        .small()
                        .label(tr!("settings.remote.android"))
                        .on_click(|_, _, cx| cx.open_url(ANDROID_APP_URL)),
                )
                .child(
                    Button::new("settings-remote-iphone-app")
                        .small()
                        .label(tr!("settings.remote.iphone"))
                        .on_click(|_, _, cx| cx.open_url(IPHONE_APP_URL)),
                ),
            cx,
        )
    }

    fn render_remote_network_section(
        &self,
        settings: &SettingsModalState,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let muted = cx.theme().muted_foreground;
        let mut network = SettingsSection::new(
            tr_key!("settings.remote.network_security"),
            query,
            &[
                "network",
                "lan",
                "wifi",
                "localhost",
                "port",
                "nginx",
                "https",
                "tailscale",
                "approvals",
                "docs",
                "github",
            ],
        );
        network.row(
            tr_key!("settings.remote.network_access"),
            &["lan", "wifi", "localhost", "nginx", "proxy", "bind"],
            |label| self.render_remote_bind_mode_row(label, cx),
        );
        network.row(
            tr_key!("settings.remote.server_port"),
            &["port", "4789", "tcp"],
            |label| self.render_remote_port_row(label, settings, cx),
        );
        network.row(
            tr_key!("settings.remote.public_url_optional"),
            &[
                "domain",
                "https",
                "nginx",
                "tailscale",
                "reverse proxy",
                "url",
            ],
            |label| self.render_remote_public_url_row(label, settings, cx),
        );
        network.row(
            tr_key!("settings.remote.allow_remote_approvals"),
            &["permissions", "plans", "security", "read only"],
            |label| {
                let allow = self.config.remote.allow_approvals;
                self.render_toggle_row(
                    label,
                    tr!("settings.remote.allow_paired_phones_to_approve_or"),
                    "settings-remote-allow-approvals",
                    allow,
                    cx,
                    Self::toggle_remote_allow_approvals,
                )
            },
        );
        // On Windows the chats end with the editor.
        if cfg!(unix) {
            network.row(
                tr_key!("settings.remote.stay_reachable"),
                &["closed", "quit", "background", "always on"],
                |label| {
                    self.render_toggle_row(
                        label,
                        tr!("settings.remote.stay_reachable_explained"),
                        "settings-remote-stay-reachable",
                        self.config.remote.stay_reachable,
                        cx,
                        Self::toggle_remote_stay_reachable,
                    )
                },
            );
        }
        network.row(
            tr_key!("settings.remote.setup_guide"),
            &["readme", "github", "docs", "nginx", "https", "help"],
            |label| {
                self.render_setting_row(
                    label,
                    tr!("settings.remote.step_by_step_instructions_for_home"),
                    Button::new("settings-remote-open-guide")
                        .small()
                        .label(tr!("settings.remote.open_guide_on_github"))
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.open_url(REMOTE_GUIDE_URL);
                        })),
                    cx,
                )
            },
        );
        network.finish(muted)
    }

    fn render_remote_bind_mode_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let mode = self.config.remote.bind_mode;
        let workspace = cx.weak_entity();
        self.render_setting_row(
            label,
            tr!("settings.remote.lan_lets_phones_on_your_wi"),
            Button::new("settings-remote-bind-mode")
                .small()
                .label(format!(
                    "{} ▾",
                    creso_i18n::library_text(mode.display_name())
                ))
                .dropdown_menu(move |menu, _, _| {
                    let ws_lan = workspace.clone();
                    let ws_local = workspace.clone();
                    menu.item(
                        PopupMenuItem::new(tr!("settings.remote.local_network_lan_0_0_0"))
                            .checked(mode == RemoteBindMode::Lan)
                            .on_click(move |_, _, cx| {
                                let _ = ws_lan.update(cx, |this, cx| {
                                    this.set_remote_bind_mode(RemoteBindMode::Lan, cx);
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new(tr!(
                            "settings.remote.localhost_only_reverse_proxy_127_0"
                        ))
                        .checked(mode == RemoteBindMode::Localhost)
                        .on_click(move |_, _, cx| {
                            let _ = ws_local.update(cx, |this, cx| {
                                this.set_remote_bind_mode(RemoteBindMode::Localhost, cx);
                            });
                        }),
                    )
                })
                .into_any_element(),
            cx,
        )
    }

    fn render_remote_port_row(
        &self,
        label: &'static str,
        settings: &SettingsModalState,
        cx: &Context<'_, Self>,
    ) -> Div {
        self.render_setting_row(
            label,
            tr!("settings.remote.tcp_port_for_the_companion_http"),
            setting_field_with_button(
                setting_field(6.0, Input::new(&settings.remote_port_input)),
                Button::new("settings-remote-apply-port")
                    .small()
                    .label(tr!("settings.shared.apply"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.apply_remote_inputs(cx);
                    })),
            ),
            cx,
        )
    }

    fn render_remote_public_url_row(
        &self,
        label: &'static str,
        settings: &SettingsModalState,
        cx: &Context<'_, Self>,
    ) -> Div {
        self.render_setting_row(
            label,
            tr!("settings.remote.optional_override_for_qr_codes_when"),
            setting_field_with_button(
                setting_field(14.0, Input::new(&settings.remote_public_url_input)),
                Button::new("settings-remote-apply-url")
                    .small()
                    .label(tr!("settings.shared.apply"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.apply_remote_inputs(cx);
                    })),
            ),
            cx,
        )
    }

    pub(crate) fn render_onboarding_remote(&self, cx: &Context<'_, Self>) -> Div {
        let enabled = self.config.remote.enabled;
        let mut page = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_lg()
                    .font_weight(creso_kit::FontWeight::SEMIBOLD)
                    .child(tr!("settings.shared.remote_companion")),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr!("onboarding.remote.description")),
            )
            .child(self.render_toggle_row(
                tr!("settings.remote.enable_remote_companion"),
                tr!("onboarding.remote.network"),
                "onboarding-remote-enabled",
                enabled,
                cx,
                Self::toggle_remote_enabled,
            ))
            .child(self.render_connect_devices_row(
                tr!("settings.remote.connect_my_devices"),
                "onboarding-remote-connect-devices",
                cx,
            ));
        if enabled {
            let status = RemoteService::status(cx);
            page = page.child(render_remote_status_banner(&status, cx));
            if matches!(status, creso_remote::RemoteServerStatus::Running { .. }) {
                page = page.child(render_remote_pairing_card(&status, cx));
            }
        }
        page
    }

    pub(crate) fn toggle_remote_enabled(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.config.remote.enabled = !self.config.remote.enabled;
        self.persist_config_async(cx);
        refresh_remote_firewall(self, true, cx);
        cx.notify();
    }

    pub(crate) fn toggle_remote_connect_devices(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.config.remote.connect_devices = !self.config.remote.connect_devices;
        self.persist_config_async(cx);
        cx.notify();
    }

    pub(crate) fn toggle_remote_allow_approvals(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.config.remote.allow_approvals = !self.config.remote.allow_approvals;
        self.persist_config_async(cx);
        cx.notify();
    }

    pub(crate) fn toggle_remote_stay_reachable(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.config.remote.stay_reachable = !self.config.remote.stay_reachable;
        self.persist_config_async(cx);
        cx.notify();
    }

    pub(crate) fn set_remote_bind_mode(
        &mut self,
        mode: RemoteBindMode,
        cx: &mut Context<'_, Self>,
    ) {
        if self.config.remote.bind_mode == mode {
            return;
        }
        self.config.remote.bind_mode = mode;
        self.persist_config_async(cx);
        refresh_remote_firewall(self, true, cx);
        cx.notify();
    }

    pub(crate) fn apply_remote_inputs(&mut self, cx: &mut Context<'_, Self>) {
        let Some(settings) = self.modal.settings() else {
            return;
        };
        let raw_port = settings.remote_port_input.read(cx).value().to_string();
        let raw_url = settings
            .remote_public_url_input
            .read(cx)
            .value()
            .to_string();

        if let Err(err) =
            apply_validated_remote_inputs(&mut self.config.remote, &raw_port, &raw_url)
        {
            self.set_error(err);
            cx.notify();
            return;
        }
        self.persist_config_async(cx);
        refresh_remote_firewall(self, true, cx);
        self.set_info(tr!("settings.remote.saved_remote_companion_settings"));
        cx.notify();
    }
}

/// Validates both Remote Companion fields before mutating `config` so a rejected Apply never
/// leaves a partial edit behind in memory.
fn apply_validated_remote_inputs(
    config: &mut creso_core::RemoteAccessConfig,
    raw_port: &str,
    raw_url: &str,
) -> Result<(), String> {
    let port = parse_remote_port(raw_port)?;
    let public_url = normalize_public_url(raw_url).map_err(str::to_owned)?;
    config.port = port;
    config.public_url = public_url;
    Ok(())
}

fn parse_remote_port(raw: &str) -> Result<u16, String> {
    let parsed: u16 = raw.trim().parse().map_err(|_| {
        tr!(
            "settings.remote.port_must_be_a_number_between",
            min_remote_port = MIN_REMOTE_PORT
        )
    })?;
    if parsed < MIN_REMOTE_PORT {
        return Err(tr!(
            "settings.remote.port_must_be_at_least_non",
            min_remote_port = MIN_REMOTE_PORT
        ));
    }
    Ok(parsed)
}

/// Trims whitespace and trailing slashes from the public URL; it must be empty or use HTTP(S).
fn normalize_public_url(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        Ok(trimmed.to_owned())
    } else {
        Err(tr!("settings.remote.public_url_must_start_with_http"))
    }
}

#[cfg(test)]
mod tests;
