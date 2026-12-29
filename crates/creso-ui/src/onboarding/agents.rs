//! Interactive Agents wizard step: list all built-in providers from [`ALL_PROVIDERS`], lazily
//! probe installed CLIs in the background, let the user pick several agents (only those stay
//! enabled in `agents.json`), install missing CLIs via the CLI manager, point to Settings for
//! logging in, and show a compact "Useful shortcuts" reference.

use creso_agents::{ALL_PROVIDERS, CliStatus, ProviderId};
use creso_kit::component::button::Button;
use creso_kit::component::checkbox::Checkbox;
use creso_kit::component::{ActiveTheme, Disableable as _, Sizable as _};
use creso_kit::{
    Context, Div, InteractiveElement, ParentElement, ScrollHandle, Stateful,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px, rems,
};
use creso_ui_agents::editor::AppChats as _;

use crate::actions::{KeyStyle, shortcut_text};
use crate::agent_registry::SharedCliState;
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;
use creso_ui_agents::agent_panel::state::CliTaskProgress;
use creso_ui_chat::provider_icon;

/// Shortcut rows shown in the compact "Useful shortcuts" block (`keys`, `description`).
/// The keys are [`shortcut_text`] templates, so they reflect the chosen style and overrides.
pub(crate) const ONBOARDING_SHORTCUTS: &[(&str, creso_i18n::Key)] = &[
    (
        "{open_folder}",
        tr_key!("onboarding.agents.open_project_folder"),
    ),
    (
        "{quick_open}",
        tr_key!("onboarding.agents.find_file_quick_open"),
    ),
    (
        "{toggle_terminal}",
        tr_key!("onboarding.agents.toggle_terminal"),
    ),
    (
        "{toggle_sidebar}",
        tr_key!("onboarding.agents.toggle_sidebar"),
    ),
    (
        "{toggle_agent_dock}",
        tr_key!("onboarding.agents.agent_dock_beside_code"),
    ),
    (
        "{toggle_agent_fullscreen}",
        tr_key!("onboarding.agents.fullscreen_ai_workspace"),
    ),
    (
        "{open_theme_picker}",
        tr_key!("onboarding.agents.color_theme_picker"),
    ),
    ("{open_settings}", tr_key!("onboarding.shared.settings")),
];

/// Display state of one provider row in the onboarding Agents step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AgentRowStatus {
    Checking,
    Installing(String),
    Installed(Option<String>),
    NotInstalled(Option<String>),
}

/// Computes the display state for `provider` from the CLI cache and running task progress.
#[must_use]
pub(crate) fn agent_row_status(
    status: Option<&CliStatus>,
    task: Option<&CliTaskProgress>,
    is_pending: bool,
) -> AgentRowStatus {
    if let Some(task) = task
        && task.running
    {
        return AgentRowStatus::Installing(task.action_label());
    }
    if is_pending {
        return AgentRowStatus::Checking;
    }
    if let Some(st) = status
        && st.is_installed()
    {
        return AgentRowStatus::Installed(st.version.clone());
    }
    let detail = status
        .and_then(|st| st.detail.as_deref())
        .map(str::trim)
        .filter(|detail| !detail.is_empty() && *detail != "Not installed")
        .map(ToOwned::to_owned);
    AgentRowStatus::NotInstalled(detail)
}

/// Short human-readable status text shown beside a provider name.
#[must_use]
pub(crate) fn agent_status_label(status: &AgentRowStatus) -> String {
    match status {
        AgentRowStatus::Checking => String::from(tr!("onboarding.agents.checking")),
        AgentRowStatus::Installing(label) => label.clone(),
        AgentRowStatus::Installed(Some(version)) => tr!("onboarding.agents.installed_2", version),
        AgentRowStatus::Installed(None) => String::from(tr!("onboarding.shared.installed")),
        AgentRowStatus::NotInstalled(Some(detail)) => detail.clone(),
        AgentRowStatus::NotInstalled(None) => String::from(tr!("onboarding.agents.not_installed")),
    }
}

/// Starts background CLI detection for all providers only when the Agents step opens (#309).
/// On a first run, only the default agent starts selected (once); a re-run keeps the current choice.
pub(super) fn enter_step(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    SharedCliState::ensure_all_detected(&mut cx.chats());
    let Some(ActiveModal::Onboarding(state)) = &mut ws.modal.active else {
        return;
    };
    if state.is_rerun || state.agents_initialized {
        return;
    }
    state.agents_initialized = true;
    let keep = ws.chat().agent_state(cx).profiles.default_provider;
    ws.with_chat(cx, |chat, cx| chat.select_only_agent_provider(keep, cx));
}

/// Renders the interactive Agents step: provider picker + CLI install actions + built-in MCP
/// server opt-in + compact shortcuts.
pub(super) fn render_step(
    ws: &CresoWorkspace,
    scroll: &ScrollHandle,
    (enable_cresoedit_mcp, enable_agent_setup): (bool, bool),
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let profiles = &ws.chat().agent_state(cx).profiles;
    let cli = cx.chat_state::<SharedCliState>();

    let mut list = div()
        .id("onboarding-agents-list")
        .track_scroll(scroll)
        .overflow_y_scroll()
        .max_h(rems(11.5))
        .flex()
        .flex_col()
        .gap_1p5();

    for (index, provider) in ALL_PROVIDERS.into_iter().enumerate() {
        let status = cli.and_then(|state| state.cli_statuses.get(&provider));
        let task = cli.and_then(|state| state.cli_tasks.get(&provider));
        let is_pending = cli.is_none_or(|state| state.is_pending(provider));
        let row_status = agent_row_status(status, task, is_pending);
        let last_error = task
            .filter(|t| !t.running)
            .and_then(|t| t.last_result.as_ref())
            .filter(|(ok, _)| !ok && !matches!(row_status, AgentRowStatus::Installed(_)))
            .map(|(_, message)| message.as_str());
        list = list.child(render_provider_row(
            index,
            provider,
            profiles.is_provider_enabled(provider),
            &row_status,
            last_error,
            cx,
        ));
    }

    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_lg()
                        .font_weight(creso_kit::FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(tr!("onboarding.agents.choose_your_coding_agents")),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(shortcut_text(tr_template!(
                            "onboarding.agents.select_the_agents_you_want_to"
                        ))),
                ),
        )
        .child(list)
        .child(render_cresoedit_mcp_opt_in(
            enable_cresoedit_mcp,
            enable_agent_setup,
            cx,
        ))
        .child(render_compact_shortcuts(cx))
}

fn render_cresoedit_mcp_opt_in(
    enabled: bool,
    agent_setup: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let hint = |text: &'static str| {
        div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(text)
    };
    div()
        .flex()
        .flex_col()
        .gap_1()
        .pt_2()
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            Checkbox::new("onboarding-cresoedit-mcp-server")
                .label(tr!("onboarding.agents.let_agents_see_the_editor_and"))
                .checked(enabled)
                .on_click(cx.listener(|workspace, checked: &bool, _, cx| {
                    if let Some(ActiveModal::Onboarding(state)) = &mut workspace.modal.active {
                        state.enable_cresoedit_mcp = *checked;
                    }
                    cx.notify();
                })),
        )
        .child(hint(tr!(
            "onboarding.agents.read_only_context_so_parallel_agents"
        )))
        .child(
            Checkbox::new("onboarding-agent-setup-changes")
                .label(tr!("onboarding.agents.let_agents_propose_changes_to"))
                .checked(enabled && agent_setup)
                .disabled(!enabled)
                .on_click(cx.listener(|workspace, checked: &bool, _, cx| {
                    if let Some(ActiveModal::Onboarding(state)) = &mut workspace.modal.active {
                        state.enable_agent_setup = *checked;
                    }
                    cx.notify();
                })),
        )
        .child(hint(tr!("onboarding.agents.ask_a_chat_to_set_up")))
}

fn render_provider_row(
    index: usize,
    provider: ProviderId,
    selected: bool,
    status: &AgentRowStatus,
    last_error: Option<&str>,
    cx: &Context<'_, CresoWorkspace>,
) -> Stateful<Div> {
    let theme = cx.theme();
    let can_install = matches!(
        status,
        AgentRowStatus::NotInstalled(_) | AgentRowStatus::Installing(_)
    );
    let installing = matches!(status, AgentRowStatus::Installing(_));

    let mut row = div()
        .id(("onboarding-agent-provider", index))
        .flex()
        .flex_col()
        .gap_1()
        .px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(if selected {
            theme.muted_foreground
        } else {
            theme.border
        })
        .bg(if selected {
            theme.sidebar_accent
        } else {
            theme.popover
        })
        .hover(|s| s.bg(cx.theme().secondary.opacity(0.7)))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.with_chat(cx, |chat, cx| chat.toggle_onboarding_agent(provider, cx));
        }))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(render_provider_identity(provider, selected, status, cx))
                .when(can_install, |el| {
                    el.child(
                        div()
                            .id(("onboarding-agent-install-wrap", index))
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(
                                Button::new(("onboarding-agent-install", index))
                                    .xsmall()
                                    .label(if installing {
                                        tr!("onboarding.agents.installing")
                                    } else {
                                        tr!("common.install")
                                    })
                                    .disabled(installing)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.with_chat(cx, |chat, cx| {
                                            chat.install_agent_cli(provider, window, cx);
                                        });
                                    })),
                            ),
                    )
                }),
        );

    if let Some(error) = last_error {
        row = row.child(
            div()
                .text_xs()
                .text_color(theme.warning)
                .truncate()
                .child(error.to_owned()),
        );
    }
    row
}

fn render_provider_identity(
    provider: ProviderId,
    selected: bool,
    status: &AgentRowStatus,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let dot_color = match status {
        AgentRowStatus::Checking => theme.muted_foreground,
        AgentRowStatus::Installing(_) => theme.primary,
        AgentRowStatus::Installed(_) => theme.success,
        AgentRowStatus::NotInstalled(_) => theme.warning,
    };
    let status_text = agent_status_label(status);
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .min_w(px(0.))
        .flex_1()
        .child(
            div()
                .size(px(10.))
                .flex_shrink_0()
                .rounded_sm()
                .border_1()
                .border_color(if selected {
                    theme.foreground
                } else {
                    theme.muted_foreground
                })
                .when(selected, |dot| dot.bg(theme.foreground)),
        )
        .child(provider_icon(provider))
        .child(
            div()
                .flex()
                .flex_col()
                .min_w(px(0.))
                .flex_1()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(creso_kit::FontWeight::SEMIBOLD)
                                .text_color(theme.foreground)
                                .child(provider.display_name()),
                        )
                        .when(selected, |el| {
                            el.child(
                                div()
                                    .text_xs()
                                    .px_1p5()
                                    .rounded_sm()
                                    .bg(theme.secondary)
                                    .text_color(theme.secondary_foreground)
                                    .child(tr!("onboarding.agents.log_in_via_settings")),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .size(px(6.))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(dot_color),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .truncate()
                                .child(status_text),
                        ),
                ),
        )
}

fn render_compact_shortcuts(cx: &Context<'_, CresoWorkspace>) -> Div {
    let theme = cx.theme();
    let key_width = if KeyStyle::current() == KeyStyle::Mac {
        rems(3.75)
    } else {
        rems(6.5)
    };

    let mid = ONBOARDING_SHORTCUTS.len().div_ceil(2);
    let left = ONBOARDING_SHORTCUTS.get(..mid).unwrap_or_default();
    let right = ONBOARDING_SHORTCUTS.get(mid..).unwrap_or_default();

    let column = |items: &[(&'static str, creso_i18n::Key)]| {
        let mut col = div().flex_1().min_w(px(0.)).flex().flex_col().gap_1();
        for (keys, label) in items {
            col = col.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w(key_width)
                            .text_xs()
                            .font_weight(creso_kit::FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child(shortcut_text(keys)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .truncate()
                            .child(label.text()),
                    ),
            );
        }
        col
    };

    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .pt_2()
        .border_t_1()
        .border_color(theme.border)
        .child(
            div()
                .text_xs()
                .font_weight(creso_kit::FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(tr!("onboarding.agents.useful_shortcuts")),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap_3()
                .child(column(left))
                .child(column(right)),
        )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use creso_agents::{ALL_PROVIDERS, CliStatus, ProviderId};

    use super::{AgentRowStatus, ONBOARDING_SHORTCUTS, agent_row_status, agent_status_label};
    use crate::actions::SHORTCUT_SPECS;
    use creso_ui_agents::agent_panel::state::CliTaskProgress;

    #[test]
    fn shortcut_list_covers_core_actions() {
        assert!(ONBOARDING_SHORTCUTS.len() >= 6);
        let keys: Vec<&str> = ONBOARDING_SHORTCUTS.iter().map(|(k, _)| *k).collect();
        for expected in [
            "{toggle_agent_dock}",
            "{toggle_agent_fullscreen}",
            "{open_folder}",
            "{open_settings}",
        ] {
            assert!(keys.contains(&expected), "{expected}");
        }
        for key in keys {
            let id = key.trim_start_matches('{').trim_end_matches('}');
            assert!(SHORTCUT_SPECS.iter().any(|spec| spec.id == id), "{key}");
        }
    }

    #[test]
    fn provider_status_reports_checking_installing_installed_and_missing() {
        assert_eq!(agent_row_status(None, None, true), AgentRowStatus::Checking);
        assert_eq!(agent_status_label(&AgentRowStatus::Checking), "Checking…");

        let running = CliTaskProgress {
            running: true,
            action: Some(creso_ui_agents::words::ChatText::Installing(
                ProviderId::Codex,
            )),
            logs: Vec::new(),
            last_result: None,
            login_profile_id: None,
        };
        assert_eq!(
            agent_row_status(None, Some(&running), true),
            AgentRowStatus::Installing(String::from("Installing Codex…"))
        );

        let installed = CliStatus {
            provider: ProviderId::Codex,
            binary_path: Some(PathBuf::from("/usr/local/bin/codex")),
            version: Some(String::from("1.2.3")),
            latest_version: None,
            update_available: None,
            install_method: None,
            healthy: true,
            detail: None,
        };
        let state = agent_row_status(Some(&installed), None, false);
        assert_eq!(agent_status_label(&state), "Installed · 1.2.3");

        let missing = agent_row_status(None, None, false);
        assert_eq!(agent_status_label(&missing), "Not installed");
        assert!(ALL_PROVIDERS.len() >= 4);
    }
}
