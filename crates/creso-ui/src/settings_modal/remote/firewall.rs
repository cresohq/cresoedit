//! Lazy Linux host-firewall check and warning banner for Settings → Remote.

use std::sync::atomic::{AtomicU64, Ordering};

use creso_core::RemoteBindMode;
use creso_remote::{FirewallPortStatus, LinuxFirewallHint};
use gpui_kit::component::{ActiveTheme, Sizable, button::Button};
use gpui_kit::{ClipboardItem, Context, Div, ParentElement, Styled, div, px, rgb};

use crate::modals::ActiveModal;
use crate::settings_modal::section::{settings_names_match, settings_query_matches};
use crate::workspace::CresoWorkspace;

/// Monotonic ticket so stale background firewall checks cannot overwrite newer results.
static NEXT_FIREWALL_CHECK: AtomicU64 = AtomicU64::new(1);

/// Keywords matching the Remote Companion section where the firewall banner appears.
pub(super) const REMOTE_SERVER_KEYWORDS: &[&str] = &[
    "remote",
    "mobile",
    "phone",
    "pwa",
    "web",
    "lan",
    "nginx",
    "tailscale",
    "qr",
    "firewall",
    "ufw",
    "firewalld",
];

/// Cached state of the lazy Linux firewall check while the Settings modal is open.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum RemoteFirewallState {
    /// Not checked yet while this Settings modal has been open.
    #[default]
    Unknown,
    /// A background check is in flight with the given monotonic ticket.
    Checking(u64),
    /// Checked for `port`; `Some(hint)` means a Linux firewall may block LAN phone connections.
    Checked {
        port: u16,
        hint: Option<LinuxFirewallHint>,
    },
}

/// Whether the Remote Companion section (and its Linux firewall banner) is visible for `query`.
pub(crate) fn remote_firewall_section_visible(query: &str) -> bool {
    let query = query.trim().to_lowercase();
    settings_names_match(
        &query,
        &[
            tr_key!("settings.shared.remote"),
            tr_key!("settings.shared.remote_companion"),
        ],
    ) || settings_query_matches(&query, REMOTE_SERVER_KEYWORDS)
}

fn settings_firewall_mut(ws: &mut CresoWorkspace) -> Option<&mut RemoteFirewallState> {
    match &mut ws.modal.active {
        Some(ActiveModal::Settings(settings)) => Some(&mut settings.remote_firewall),
        _ => None,
    }
}

/// Checks the Linux host firewall off the UI thread when Remote Companion is enabled in LAN mode.
///
/// Does nothing on non-Linux hosts or when Remote Companion is disabled / bound to localhost.
pub(crate) fn refresh_remote_firewall(
    ws: &mut CresoWorkspace,
    force: bool,
    cx: &Context<'_, CresoWorkspace>,
) {
    if !cfg!(target_os = "linux") {
        return;
    }

    let enabled = ws.config.remote.enabled;
    let bind_mode = ws.config.remote.bind_mode;
    let port = ws.config.remote.port;

    let Some(state) = settings_firewall_mut(ws) else {
        return;
    };

    if !enabled || bind_mode != RemoteBindMode::Lan {
        *state = RemoteFirewallState::Checked { port, hint: None };
        return;
    }

    if !force {
        let already_current = match state {
            RemoteFirewallState::Checking(_) => true,
            RemoteFirewallState::Checked {
                port: checked_port, ..
            } => *checked_port == port,
            RemoteFirewallState::Unknown => false,
        };
        if already_current {
            return;
        }
    }

    let ticket = NEXT_FIREWALL_CHECK.fetch_add(1, Ordering::Relaxed);
    *state = RemoteFirewallState::Checking(ticket);

    cx.spawn(async move |this, cx| {
        let hint = cx
            .background_executor()
            .spawn(async move { creso_remote::detect_linux_firewall_hint(port) })
            .await;
        let _ = this.update(cx, |ws, cx| {
            if let Some(state) = settings_firewall_mut(ws)
                && *state == RemoteFirewallState::Checking(ticket)
            {
                *state = RemoteFirewallState::Checked { port, hint };
                cx.notify();
            }
        });
    })
    .detach();
}

/// Formats the title and explanation text for a Linux firewall warning banner.
pub(super) fn firewall_banner_copy(hint: &LinuxFirewallHint) -> (String, String) {
    let fw = hint.firewall.display_name();
    match hint.status {
        FirewallPortStatus::Blocked => (
            tr!(
                "settings.firewall.linux_firewall_is_blocking_port",
                fw,
                port = hint.port
            ),
            tr!(
                "settings.firewall.phones_on_your_wi_fi_will",
                port = hint.port
            ),
        ),
        FirewallPortStatus::ActiveUnverified => (
            tr!("settings.firewall.linux_firewall_is_active", fw),
            tr!(
                "settings.firewall.if_your_phone_cannot_load_the",
                port = hint.port
            ),
        ),
    }
}

pub(super) fn render_remote_firewall_banner(
    state: &RemoteFirewallState,
    enabled: bool,
    bind_mode: RemoteBindMode,
    port: u16,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    if !enabled || bind_mode != RemoteBindMode::Lan {
        return None;
    }
    let RemoteFirewallState::Checked {
        port: checked_port,
        hint: Some(hint),
    } = state
    else {
        return None;
    };
    if *checked_port != port {
        return None;
    }

    let theme = cx.theme();
    let (title, body) = firewall_banner_copy(hint);
    let border_color = match hint.status {
        FirewallPortStatus::Blocked => rgb(0x00f5_9e0b).into(),
        FirewallPortStatus::ActiveUnverified => theme.border,
    };

    Some(
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .px_2p5()
            .py_2()
            .rounded_md()
            .bg(theme.sidebar)
            .border_1()
            .border_color(border_color)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(8.0))
                            .h(px(8.0))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(rgb(0x00f5_9e0b)),
                    )
                    .child(div().text_xs().text_color(theme.foreground).child(title)),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(body),
            )
            .child(render_firewall_command_row(hint.command.clone(), cx)),
    )
}

fn render_firewall_command_row(command: String, cx: &Context<'_, CresoWorkspace>) -> Div {
    let theme = cx.theme();
    let command_copy = command.clone();
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .px_2()
                .py_1()
                .rounded_sm()
                .bg(theme.background)
                .text_xs()
                .font_family(theme.mono_font_family.clone())
                .text_color(theme.foreground)
                .child(command),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .flex_shrink_0()
                .child(
                    Button::new("settings-remote-copy-firewall-cmd")
                        .small()
                        .label(tr!("common.copy"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(command_copy.clone()));
                            this.set_info(tr!(
                                "settings.firewall.copied_firewall_command_to_clipboard"
                            ));
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("settings-remote-recheck-firewall")
                        .small()
                        .label(tr!("settings.firewall.recheck"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            refresh_remote_firewall(this, true, cx);
                            cx.notify();
                        })),
                ),
        )
}
