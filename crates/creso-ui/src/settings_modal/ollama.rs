//! Settings → Providers: local Ollama models (on/off and host). While on, Codex, `OpenCode`, and
//! Claude Code get an "Ollama" account. The form is created when the Providers page (or a search
//! showing it) opens; the installed models are listed off the UI thread only while the page shows
//! and the setting is on, and never polled.

use creso_agents::{DEFAULT_OLLAMA_HOST, fetch_ollama_models, normalize_host};
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _,
    button::Button,
    input::{Input, InputEvent, InputState},
    switch::Switch,
};
use gpui_kit::{
    AppContext as _, Context, Div, Entity, ParentElement as _, Styled as _, Subscription, Window,
    div, rems,
};

use super::SettingsModalState;
use super::section::{SettingsSection, settings_names_match, settings_query_matches};
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

/// Search words of the section.
const KEYWORDS: &[&str] = &[
    "ollama", "local", "models", "offline", "host", "llm", "codex", "opencode", "claude",
];

/// Widest line of the status: about the width of the host field and button above it, so that a
/// long message wraps below them instead of widening the control.
const STATUS_MAX_REMS: f32 = 17.5;

pub(crate) struct OllamaForm {
    host_input: Entity<InputState>,
    status: ModelsStatus,
    _enter: Subscription,
}

/// What the form knows about the server's installed models.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ModelsStatus {
    /// Not asked (the setting is off).
    Idle,
    /// Asking the server at this host.
    Checking(String),
    Ready(Vec<String>),
    Failed(String),
}

impl ModelsStatus {
    /// The status line under the host field.
    fn describe(&self) -> String {
        match self {
            Self::Idle => String::new(),
            Self::Checking(_) => String::from(tr!("settings.ollama.checking_installed_models")),
            Self::Ready(models) if models.is_empty() => {
                String::from(tr!("settings.ollama.connected_but_no_models_are_installed"))
            }
            Self::Ready(models) => {
                const SHOWN: usize = 4;
                let mut names = models
                    .iter()
                    .take(SHOWN)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ");
                if models.len() > SHOWN {
                    names.push_str(", …");
                }
                let count = models.len();
                tr_n!("settings.ollama.installed", count, names)
            }
            Self::Failed(message) => message.clone(),
        }
    }
}

/// Whether a settings search for `query` shows the section (then it needs its form).
pub(super) fn section_visible(query: &str) -> bool {
    let query = query.trim().to_lowercase();
    !query.is_empty()
        && (settings_names_match(
            &query,
            &[
                tr_key!("settings.shared.providers"),
                tr_key!("settings.ollama.local_models"),
                tr_key!("settings.ollama.ollama_host"),
            ],
        ) || settings_query_matches(&query, KEYWORDS))
}

/// Creates the form when Settings → Providers opens, and lists the models when the setting is on.
pub(crate) fn open_settings_page(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if agent_settings_mut(ws).is_none_or(|settings| settings.ollama_form.is_some()) {
        return;
    }
    let host = ws.agent_state(cx).profiles.ollama.host.clone();
    let host_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(DEFAULT_OLLAMA_HOST)
            .default_value(host)
    });
    let enter = cx.subscribe_in(&host_input, window, |ws, _, event, _, cx| {
        if matches!(event, InputEvent::PressEnter { .. }) {
            apply_host(ws, cx);
        }
    });
    if let Some(settings) = agent_settings_mut(ws) {
        settings.ollama_form = Some(OllamaForm {
            host_input,
            status: ModelsStatus::Idle,
            _enter: enter,
        });
    }
    refresh_models(ws, cx);
}

/// Renders the "Local models" section of Settings → Providers.
pub(crate) fn render_section(
    ws: &CresoWorkspace,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let mut section =
        SettingsSection::new(tr_key!("settings.ollama.local_models"), query, KEYWORDS);
    let settings = &ws.agent_state(cx).profiles.ollama;
    let enabled = settings.enabled;
    section.row(
        tr_key!("settings.ollama.ollama"),
        &["ollama", "local models"],
        |label| {
            let switch = Switch::new("settings-ollama-enabled")
                .small()
                .checked(enabled)
                .accessibility_label(String::from(tr!("settings.ollama.use_local_ollama_models")))
                .on_change(cx.listener(|ws, enabled, _, cx| set_enabled(ws, *enabled, cx)));
            ws.render_setting_row(
                label,
                tr!("settings.ollama.adds_an_ollama_account_to_codex"),
                switch,
                cx,
            )
        },
    );
    if enabled && let Some(form) = ollama_form(ws) {
        section.row(
            tr_key!("settings.ollama.ollama_host"),
            &["ollama", "host", "url", "server"],
            |label| {
                let theme = cx.theme();
                let status_color = match form.status {
                    ModelsStatus::Failed(_) => theme.danger,
                    _ => theme.muted_foreground,
                };
                let control = div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .max_w_full()
                            .child(
                                div()
                                    .w(rems(14.0))
                                    .max_w_full()
                                    .child(Input::new(&form.host_input)),
                            )
                            .child(
                                Button::new("settings-ollama-apply-host")
                                    .small()
                                    .label(tr!("settings.shared.apply"))
                                    .on_click(cx.listener(|ws, _, _, cx| apply_host(ws, cx))),
                            ),
                    )
                    .child(
                        div()
                            .max_w(rems(STATUS_MAX_REMS))
                            .text_xs()
                            .text_color(status_color)
                            .child(form.status.describe()),
                    );
                ws.render_setting_row(
                    label,
                    tr!("settings.ollama.server_the_ollama_accounts_connect_to"),
                    control,
                    cx,
                )
            },
        );
    }
    section.finish(cx.theme().muted_foreground)
}

fn ollama_form(ws: &CresoWorkspace) -> Option<&OllamaForm> {
    match ws.modal.active.as_ref()? {
        ActiveModal::Settings(settings) => settings.ollama_form.as_ref(),
        _ => None,
    }
}

fn agent_settings_mut(ws: &mut CresoWorkspace) -> Option<&mut SettingsModalState> {
    match ws.modal.active.as_mut()? {
        ActiveModal::Settings(settings) => Some(settings),
        _ => None,
    }
}

fn set_enabled(ws: &mut CresoWorkspace, enabled: bool, cx: &mut Context<'_, CresoWorkspace>) {
    if !ws.update_agent_state(cx, |agents| agents.profiles.set_ollama_enabled(enabled)) {
        return;
    }
    ws.persist_agent_profiles_async(cx);
    refresh_models(ws, cx);
    cx.notify();
}

fn apply_host(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    let Some(form) = agent_settings_mut(ws).and_then(|s| s.ollama_form.as_ref()) else {
        return;
    };
    let host = form.host_input.read(cx).value().to_string();
    if ws.update_agent_state(cx, |agents| agents.profiles.set_ollama_host(&host)) {
        ws.persist_agent_profiles_async(cx);
    }
    refresh_models(ws, cx);
    cx.notify();
}

/// Lists the installed models off the UI thread while the setting is on; idle otherwise.
fn refresh_models(ws: &mut CresoWorkspace, cx: &Context<'_, CresoWorkspace>) {
    let settings = &ws.agent_state(cx).profiles.ollama;
    let host = settings.enabled.then(|| normalize_host(&settings.host));
    let Some(form) = agent_settings_mut(ws).and_then(|s| s.ollama_form.as_mut()) else {
        return;
    };
    let Some(host) = host else {
        form.status = ModelsStatus::Idle;
        return;
    };
    if form.status == ModelsStatus::Checking(host.clone()) {
        return;
    }
    form.status = ModelsStatus::Checking(host.clone());
    cx.spawn(async move |this, cx| {
        let asked = host.clone();
        let result = cx
            .background_executor()
            .spawn(async move { fetch_ollama_models(&asked) })
            .await;
        let _ = this.update(cx, |ws, cx| {
            let Some(form) = agent_settings_mut(ws).and_then(|s| s.ollama_form.as_mut()) else {
                return;
            };
            // A newer check (another host, or the setting turned off) replaced this one.
            if form.status != ModelsStatus::Checking(host) {
                return;
            }
            form.status = match result {
                Ok(models) => ModelsStatus::Ready(models.into_iter().map(|m| m.id).collect()),
                Err(err) => ModelsStatus::Failed(err.to_string()),
            };
            cx.notify();
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::{ModelsStatus, section_visible};

    #[test]
    fn searches_for_the_section_open_its_form() {
        assert!(section_visible("Ollama"));
        assert!(section_visible("local mod"));
        assert!(section_visible("providers"));
        assert!(!section_visible("agents"));
        assert!(!section_visible(""));
        assert!(!section_visible("font size"));
    }

    #[test]
    fn describes_the_installed_models() {
        assert_eq!(ModelsStatus::Idle.describe(), "");
        let one = ModelsStatus::Ready(vec![String::from("qwen3:4b")]);
        assert_eq!(one.describe(), "1 model installed: qwen3:4b");
        let many = ModelsStatus::Ready(["a", "b", "c", "d", "e"].map(String::from).to_vec());
        assert_eq!(many.describe(), "5 models installed: a, b, c, d, …");
        assert!(
            ModelsStatus::Ready(Vec::new())
                .describe()
                .contains("ollama pull")
        );
        let failed = ModelsStatus::Failed(String::from("Ollama is not reachable"));
        assert_eq!(failed.describe(), "Ollama is not reachable");
    }
}
