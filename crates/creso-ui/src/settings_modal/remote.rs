//! Settings → Remote tab: toggleable mobile companion server, LAN/reverse-proxy configuration,
//! native GPUI QR-code pairing, and paired-device revocation.

mod devices;
mod firewall;
mod pairing;
mod qr;
mod status;

pub(crate) use self::firewall::{
    RemoteFirewallState, refresh_remote_firewall, remote_firewall_section_visible,
};

use creso_core::{MIN_REMOTE_PORT, RemoteBindMode};
use gpui_kit::component::{
    ActiveTheme, Sizable,
    button::Button,
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu, PopupMenuItem},
};
use gpui_kit::{
    AppContext, Context, Div, Entity, IntoElement, ParentElement, Styled, Subscription, Window,
    div, rems,
};

use self::devices::render_remote_devices_card;
use self::firewall::{REMOTE_SERVER_KEYWORDS, render_remote_firewall_banner};
use self::pairing::render_remote_pairing_card;
use self::status::render_remote_status_banner;
use super::SettingsModalState;
use super::section::{SettingsSection, settings_page};
use crate::remote_bridge::RemoteService;
use crate::workspace::CresoWorkspace;

/// GitHub setup guide for Remote Companion (LAN, nginx HTTPS PWA install, Tailscale Serve).
const REMOTE_GUIDE_URL: &str =
    "https://github.com/cresohq/cresoedit/blob/main/docs/remote-companion.md";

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

        let mut server = SettingsSection::new("Remote Companion", query, REMOTE_SERVER_KEYWORDS);
        server.row(
            "Enable Remote Companion",
            &["remote server", "mobile", "phone", "toggle"],
            |label| {
                let enabled = self.config.remote.enabled;
                self.render_setting_row(
                    label,
                    "Serve the mobile web companion for active chats, approvals, models, archive, and Git status. Uses zero resources when off.",
                    Self::render_pill_choice(
                        "settings-remote-enabled",
                        if enabled { "On" } else { "Off" },
                        enabled,
                        cx,
                        Self::toggle_remote_enabled,
                    ),
                    cx,
                )
            },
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
            "Pair a Phone or Browser",
            query,
            &["qr", "pair", "code", "phone", "connect", "setup", "guide"],
        );
        pairing.row(
            "Connect a mobile device",
            &["qr code", "pair", "phone"],
            |_| render_remote_pairing_card(&status, cx),
        );

        let devices = RemoteService::list_devices(cx);
        let mut paired = SettingsSection::new(
            "Paired Devices",
            query,
            &["devices", "revoke", "token", "security"],
        );
        paired.row("Paired devices", &["revoke", "disconnect"], |_| {
            render_remote_devices_card(
                &devices,
                matches!(status, creso_remote::RemoteServerStatus::Standby),
                cx,
            )
        });

        settings_page([
            server.finish(muted),
            pairing.finish(muted),
            paired.finish(muted),
            self.render_remote_pinned_projects_section(query, cx),
            self.render_remote_network_section(settings, query, cx),
        ])
    }

    fn render_remote_network_section(
        &self,
        settings: &SettingsModalState,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let muted = cx.theme().muted_foreground;
        let mut network = SettingsSection::new(
            "Network & Security",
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
            "Network access",
            &["lan", "wifi", "localhost", "nginx", "proxy", "bind"],
            |label| self.render_remote_bind_mode_row(label, cx),
        );
        network.row("Server port", &["port", "4789", "tcp"], |label| {
            self.render_remote_port_row(label, settings, cx)
        });
        network.row(
            "Public URL (optional)",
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
            "Allow remote approvals",
            &["permissions", "plans", "security", "read only"],
            |label| {
                let allow = self.config.remote.allow_approvals;
                self.render_setting_row(
                    label,
                    "Allow paired phones to approve or reject agent tool permissions and plans.",
                    Self::render_pill_choice(
                        "settings-remote-allow-approvals",
                        if allow { "On" } else { "Off" },
                        allow,
                        cx,
                        Self::toggle_remote_allow_approvals,
                    ),
                    cx,
                )
            },
        );
        network.row(
            "Setup guide",
            &["readme", "github", "docs", "nginx", "https", "pwa", "help"],
            |label| {
                self.render_setting_row(
                    label,
                    "Step-by-step instructions for home Wi-Fi, nginx HTTPS (full-screen PWA install), and Tailscale.",
                    Button::new("settings-remote-open-guide")
                        .small()
                        .label("Open Guide on GitHub ↗")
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
            "LAN lets phones on your Wi-Fi connect directly. Localhost Only restricts listening to 127.0.0.1 for nginx or Tailscale Serve.",
            Button::new("settings-remote-bind-mode")
                .small()
                .label(format!("{} ▾", mode.display_name()))
                .dropdown_menu(move |menu, _, _| {
                    let ws_lan = workspace.clone();
                    let ws_local = workspace.clone();
                    menu.item(
                        PopupMenuItem::new("Local Network (LAN) — 0.0.0.0")
                            .checked(mode == RemoteBindMode::Lan)
                            .on_click(move |_, _, cx| {
                                let _ = ws_lan.update(cx, |this, cx| {
                                    this.set_remote_bind_mode(RemoteBindMode::Lan, cx);
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new("Localhost Only (Reverse Proxy) — 127.0.0.1")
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
            "TCP port for the companion HTTP & WebSocket server (default 4789).",
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .w(rems(6.0))
                        .child(Input::new(&settings.remote_port_input)),
                )
                .child(
                    Button::new("settings-remote-apply-port")
                        .small()
                        .label("Apply")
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
            "Optional override for QR codes when exposed via nginx HTTPS or Tailscale (e.g. https://creso.example.com). Leave empty for direct LAN access.",
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .w(rems(14.0))
                        .child(Input::new(&settings.remote_public_url_input)),
                )
                .child(
                    Button::new("settings-remote-apply-url")
                        .small()
                        .label("Apply")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.apply_remote_inputs(cx);
                        })),
                ),
            cx,
        )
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

    pub(crate) fn toggle_remote_allow_approvals(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.config.remote.allow_approvals = !self.config.remote.allow_approvals;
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
        let Some(crate::modals::ActiveModal::Settings(settings)) = &self.modal.active else {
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
        self.set_info("Saved Remote Companion settings.");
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
    let parsed: u16 = raw
        .trim()
        .parse()
        .map_err(|_| format!("Port must be a number between {MIN_REMOTE_PORT} and 65535."))?;
    if parsed < MIN_REMOTE_PORT {
        return Err(format!(
            "Port must be at least {MIN_REMOTE_PORT} (non-privileged)."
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
        Err("Public URL must start with http:// or https:// (or be empty).")
    }
}

#[cfg(test)]
mod tests;
