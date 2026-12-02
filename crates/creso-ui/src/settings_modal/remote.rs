//! Settings → Remote tab: toggleable mobile companion server, LAN/reverse-proxy configuration,
//! native GPUI QR-code pairing, and paired-device revocation.

use std::time::{SystemTime, UNIX_EPOCH};

use creso_core::{MIN_REMOTE_PORT, RemoteBindMode};
use creso_remote::{PairedDeviceInfo, QrMatrix, RemoteServerStatus};
use gpui_kit::component::{
    ActiveTheme, Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu, PopupMenuItem},
};
use gpui_kit::{
    AppContext, Bounds, ClipboardItem, Context, Div, Entity, IntoElement, ParentElement, Styled,
    Subscription, Window, canvas, div, fill, point, px, rems, rgb, size,
};

use super::SettingsModalState;
use super::section::{SettingsSection, settings_page};
use crate::remote_bridge::RemoteService;
use crate::workspace::CresoWorkspace;

/// GitHub setup guide for Remote Companion (LAN, nginx HTTPS PWA install, Tailscale Serve).
const REMOTE_GUIDE_URL: &str =
    "https://github.com/cresohq/cresoedit/blob/main/docs/remote-companion.md";

/// Standard ISO/IEC 18004 QR quiet zone width in modules on every side.
const QR_QUIET_MODULES: usize = 4;

/// Target rendered QR card side length in logical pixels (including quiet zone).
const QR_TARGET_SIDE_PX: f32 = 216.0;

/// Horizontal run of consecutive dark QR modules inside one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DarkQrRun {
    start_x: usize,
    len: usize,
}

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
            "Remote Companion",
            query,
            &[
                "remote",
                "mobile",
                "phone",
                "pwa",
                "web",
                "lan",
                "nginx",
                "tailscale",
                "qr",
            ],
        );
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
            server.child(self.render_remote_status_banner(&status, cx));
        }
        let mut pairing = SettingsSection::new(
            "Pair a Phone or Browser",
            query,
            &["qr", "pair", "code", "phone", "connect", "setup", "guide"],
        );
        pairing.row(
            "Connect a mobile device",
            &["qr code", "pair", "phone"],
            |_| self.render_remote_pairing_card(&status, cx),
        );

        let devices = RemoteService::list_devices(cx);
        let mut paired = SettingsSection::new(
            "Paired Devices",
            query,
            &["devices", "revoke", "token", "security"],
        );
        paired.row("Paired devices", &["revoke", "disconnect"], |_| {
            self.render_remote_devices_card(&devices, cx)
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

    fn render_remote_status_banner(
        &self,
        status: &RemoteServerStatus,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let _ = self;
        match status {
            RemoteServerStatus::Stopped => div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px_2p5()
                .py_1p5()
                .rounded_md()
                .bg(theme.sidebar)
                .child(
                    div()
                        .w(px(8.0))
                        .h(px(8.0))
                        .rounded_full()
                        .bg(theme.muted_foreground),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("Server stopped — no open ports or background threads."),
                ),
            RemoteServerStatus::Running {
                bound_addr,
                access_url,
                connected_clients,
            } => Self::render_running_status_banner(bound_addr, access_url, *connected_clients, cx),
            RemoteServerStatus::Failed(err) => div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .px_2p5()
                .py_1p5()
                .rounded_md()
                .bg(theme.sidebar)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .min_w(px(0.0))
                        .child(
                            div()
                                .w(px(8.0))
                                .h(px(8.0))
                                .rounded_full()
                                .flex_shrink_0()
                                .bg(rgb(0x00ef_4444)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(0x00ef_4444))
                                .child(format!("Failed to start: {err}")),
                        ),
                )
                .child(
                    Button::new("settings-remote-retry")
                        .small()
                        .label("Retry")
                        .on_click(cx.listener(|_, _, _, cx| {
                            RemoteService::restart(cx);
                        })),
                ),
        }
    }

    fn render_running_status_banner(
        bound_addr: &str,
        access_url: &str,
        connected_clients: usize,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let url_copy = access_url.to_owned();
        let clients_label = if connected_clients == 1 {
            String::from("1 connected")
        } else {
            format!("{connected_clients} connected")
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .bg(theme.sidebar)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .min_w(px(0.0))
                    .child(
                        div()
                            .w(px(8.0))
                            .h(px(8.0))
                            .rounded_full()
                            .bg(rgb(0x0022_c55e)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.foreground)
                                    .child(format!("Running on {bound_addr} · {clients_label}")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(format!("URL: {access_url}")),
                            ),
                    ),
            )
            .child(
                Button::new("settings-remote-copy-url")
                    .small()
                    .label("Copy URL")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(url_copy.clone()));
                        this.set_info("Copied remote URL to clipboard.");
                        cx.notify();
                    })),
            )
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

    fn render_remote_pairing_card(
        &self,
        status: &RemoteServerStatus,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let _ = self;
        if !matches!(status, RemoteServerStatus::Running { .. }) {
            return div()
                .px_2p5()
                .py_2()
                .rounded_md()
                .bg(theme.sidebar)
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("Enable Remote Companion above to generate a pairing QR code.");
        }

        let Some((pairing, pairing_url, qr)) = RemoteService::active_pairing_display(cx) else {
            return Self::render_idle_pairing_prompt(cx);
        };

        Self::render_active_pairing_qr(&pairing, pairing_url, &qr, cx)
    }

    fn render_idle_pairing_prompt(cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3()
            .py_2p5()
            .rounded_md()
            .bg(theme.sidebar)
            .border_1()
            .border_color(theme.primary)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.foreground)
                            .child("Pair a Phone or Mobile Browser"),
                    )
                    .child(div().text_xs().text_color(theme.muted_foreground).child(
                        "Generates a one-time QR code & 12-character code (valid 2 minutes).",
                    )),
            )
            .child(
                Button::new("settings-remote-start-pair")
                    .primary()
                    .small()
                    .label("Pair Device")
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Err(err) = RemoteService::start_pairing(cx) {
                            this.set_error(err);
                        }
                        cx.notify();
                    })),
            )
    }

    fn render_active_pairing_qr(
        pairing: &creso_remote::ActivePairing,
        pairing_url: String,
        qr: &QrMatrix,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let remaining = pairing.remaining_secs();
        let code_copy = pairing.code.clone();
        let url_copy = pairing_url.clone();

        div()
            .flex()
            .flex_row()
            .items_start()
            .gap_3()
            .px_2p5()
            .py_2p5()
            .rounded_md()
            .bg(theme.sidebar)
            .child(render_qr_matrix(qr))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.foreground)
                            .child("Scan with your phone camera"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "One-time code: {}  (expires in {remaining}s)",
                                pairing.code
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(pairing_url),
                    )
                    .child(Self::render_pairing_action_buttons(url_copy, code_copy, cx)),
            )
    }

    fn render_pairing_action_buttons(
        url_copy: String,
        code_copy: String,
        cx: &Context<'_, Self>,
    ) -> Div {
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_1p5()
            .pt_1()
            .child(
                Button::new("settings-remote-copy-pair-url")
                    .small()
                    .label("Copy Link")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(url_copy.clone()));
                        this.set_info("Copied pairing link.");
                        cx.notify();
                    })),
            )
            .child(
                Button::new("settings-remote-copy-pair-code")
                    .small()
                    .label("Copy Code")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(code_copy.clone()));
                        this.set_info("Copied pairing code.");
                        cx.notify();
                    })),
            )
            .child(
                Button::new("settings-remote-cancel-pair")
                    .small()
                    .label("Cancel")
                    .on_click(cx.listener(|_, _, _, cx| {
                        RemoteService::cancel_pairing(cx);
                    })),
            )
    }

    fn render_remote_devices_card(
        &self,
        devices: &[PairedDeviceInfo],
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let _ = self;
        if devices.is_empty() {
            return div()
                .px_2p5()
                .py_2()
                .rounded_md()
                .bg(theme.sidebar)
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("No devices paired yet.");
        }

        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let mut container = div().flex().flex_col().gap_1p5();
        for device in devices {
            let id_for_btn = device.id.clone();
            let btn_id = format!("settings-remote-revoke-{}", device.id);
            let meta_line =
                format_device_activity(device.created_at_secs, device.last_seen_at_secs, now_secs);
            container = container.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2p5()
                    .py_1p5()
                    .rounded_md()
                    .bg(theme.sidebar)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.foreground)
                                    .child(device.label.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(meta_line),
                            ),
                    )
                    .child(
                        Button::new(btn_id)
                            .small()
                            .label("Revoke")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                RemoteService::revoke_device(&id_for_btn, cx);
                                this.set_info("Revoked remote device.");
                                cx.notify();
                            })),
                    ),
            );
        }

        if devices.len() > 1 {
            container = container.child(
                div().flex().justify_end().pt_0p5().child(
                    Button::new("settings-remote-revoke-all")
                        .small()
                        .label("Revoke All Devices")
                        .on_click(cx.listener(|this, _, _, cx| {
                            RemoteService::revoke_all_devices(cx);
                            this.set_info("Revoked all remote devices.");
                            cx.notify();
                        })),
                ),
            );
        }
        container
    }

    pub(crate) fn toggle_remote_enabled(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.config.remote.enabled = !self.config.remote.enabled;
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

        match parse_remote_port(&raw_port) {
            Ok(port) => {
                self.config.remote.port = port;
            }
            Err(err) => {
                self.set_error(err);
                cx.notify();
                return;
            }
        }

        let trimmed_url = raw_url.trim().trim_end_matches('/').to_owned();
        if !trimmed_url.is_empty()
            && !trimmed_url.starts_with("http://")
            && !trimmed_url.starts_with("https://")
        {
            self.set_error("Public URL must start with http:// or https:// (or be empty).");
            cx.notify();
            return;
        }
        self.config.remote.public_url = trimmed_url;
        self.persist_config_async(cx);
        self.set_info("Saved Remote Companion settings.");
        cx.notify();
    }
}

fn qr_layout_metrics(qr_size: usize) -> (f32, f32) {
    let total_modules = qr_size.saturating_add(QR_QUIET_MODULES.saturating_mul(2));
    let total_units = f32::from(u16::try_from(total_modules).unwrap_or(u16::MAX)).max(1.0);
    // Exact integer module size avoids subpixel misalignment across rows.
    let module_px = (QR_TARGET_SIDE_PX / total_units).floor().clamp(3.0, 6.0);
    let side_px = module_px * total_units;
    (module_px, side_px)
}

fn render_qr_matrix(qr: &QrMatrix) -> Div {
    let (module_px, side_px) = qr_layout_metrics(qr.size);
    let rows: Vec<Vec<DarkQrRun>> = qr
        .modules
        .iter()
        .map(|row| compress_dark_qr_runs(row))
        .collect();

    div()
        .w(px(side_px))
        .h(px(side_px))
        .flex_shrink_0()
        .rounded_sm()
        .overflow_hidden()
        .bg(rgb(0x00ff_ffff))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    window.paint_quad(fill(bounds, rgb(0x00ff_ffff)));
                    for (y, runs) in rows.iter().enumerate() {
                        let y_units = f32::from(
                            u16::try_from(y.saturating_add(QR_QUIET_MODULES)).unwrap_or(u16::MAX),
                        );
                        let top = bounds.origin.y + px(y_units * module_px);
                        for run in runs {
                            let x_units = f32::from(
                                u16::try_from(run.start_x.saturating_add(QR_QUIET_MODULES))
                                    .unwrap_or(u16::MAX),
                            );
                            let len_units = f32::from(u16::try_from(run.len).unwrap_or(u16::MAX));
                            let quad = Bounds::new(
                                point(bounds.origin.x + px(x_units * module_px), top),
                                size(px(len_units * module_px), px(module_px)),
                            );
                            window.paint_quad(fill(quad, rgb(0x0000_0000)));
                        }
                    }
                },
            )
            .w(px(side_px))
            .h(px(side_px)),
        )
}

fn compress_dark_qr_runs(row: &[bool]) -> Vec<DarkQrRun> {
    let mut runs: Vec<DarkQrRun> = Vec::new();
    let mut x = 0_usize;
    while x < row.len() {
        if row.get(x).copied() == Some(true) {
            let start_x = x;
            while row.get(x).copied() == Some(true) {
                x = x.saturating_add(1);
            }
            runs.push(DarkQrRun {
                start_x,
                len: x.saturating_sub(start_x),
            });
        } else {
            x = x.saturating_add(1);
        }
    }
    runs
}

fn format_device_activity(created_at_secs: u64, last_seen_secs: u64, now_secs: u64) -> String {
    let last_active = format_relative_age(last_seen_secs, now_secs);
    let added = format_relative_age(created_at_secs, now_secs);
    format!("Last active {last_active} · Added {added}")
}

fn format_relative_age(ts_secs: u64, now_secs: u64) -> String {
    if ts_secs == 0 {
        return String::from("unknown");
    }
    let delta = now_secs.saturating_sub(ts_secs);
    if delta < 45 {
        String::from("just now")
    } else if delta < 3_600 {
        let mins = (delta / 60).max(1);
        format!("{mins}m ago")
    } else if delta < 86_400 {
        let hours = delta / 3_600;
        format!("{hours}h ago")
    } else {
        let days = delta / 86_400;
        if days == 1 {
            String::from("1 day ago")
        } else {
            format!("{days} days ago")
        }
    }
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

#[cfg(test)]
mod tests {
    use super::{
        DarkQrRun, compress_dark_qr_runs, format_device_activity, parse_remote_port,
        qr_layout_metrics,
    };

    #[test]
    fn device_activity_formats_relative_timestamps() {
        let now = 1_700_000_000;
        assert_eq!(
            format_device_activity(now - 90_000, now - 10, now),
            "Last active just now · Added 1 day ago"
        );
        assert_eq!(
            format_device_activity(now - 7_200, now - 300, now),
            "Last active 5m ago · Added 2h ago"
        );
    }

    #[test]
    fn qr_row_compression_extracts_dark_runs_with_exact_offsets() {
        assert_eq!(
            compress_dark_qr_runs(&[true, true, false, true, false, false, true]),
            vec![
                DarkQrRun { start_x: 0, len: 2 },
                DarkQrRun { start_x: 3, len: 1 },
                DarkQrRun { start_x: 6, len: 1 },
            ]
        );
    }

    #[test]
    fn qr_layout_uses_integer_module_pixels_and_full_quiet_zone() {
        let (module_px, side_px) = qr_layout_metrics(33);
        assert_eq!(module_px.fract(), 0.0);
        assert!((3.0..=6.0).contains(&module_px));
        assert_eq!(side_px, module_px * 41.0);
    }

    #[test]
    fn remote_port_validation_rejects_privileged_and_non_numeric() {
        assert_eq!(parse_remote_port("4789"), Ok(4789));
        assert!(parse_remote_port("80").is_err());
        assert!(parse_remote_port("abc").is_err());
    }
}
