//! Settings → Agents: the stored Claude Code API key (Set / Clear) and the "Use API key" switch
//! on each Claude Code account. The form is created when the Agents page (or a search showing it)
//! opens and lives until Settings closes; the key is read and written off the UI thread and
//! never shown.

use creso_agents::{AccountProfile, AgentError, ApiKey, CredentialStore, ProviderId};
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _,
    button::Button,
    input::{Input, InputEvent, InputState},
    switch::Switch,
};
use gpui_kit::{
    AppContext as _, Context, Div, Entity, ParentElement as _, Styled as _, Subscription, Window,
    div, px,
};

use super::account_login::agent_settings_mut;
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

/// The provider whose API key the Agents page manages.
const PROVIDER: ProviderId = ProviderId::Claude;

pub(crate) struct ApiKeyForm {
    input: Entity<InputState>,
    state: KeyState,
    error: Option<String>,
    _enter: Subscription,
}

/// What the form knows about the stored key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KeyState {
    /// Being read, stored, or deleted; Set and Clear wait for it.
    Busy,
    Stored,
    Missing,
    /// The last read or write failed: the file may hold a broken key, so it can be cleared.
    Unknown,
}

impl KeyState {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Busy => "Checking…",
            Self::Stored => "API key stored",
            Self::Missing => "No API key stored",
            Self::Unknown => "Stored API key unreadable",
        }
    }

    pub(super) const fn can_clear(self) -> bool {
        matches!(self, Self::Stored | Self::Unknown)
    }
}

/// Creates the form when Settings → Agents opens and reads whether a key is stored.
pub(crate) fn open_settings_page(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if agent_settings_mut(ws).is_none_or(|settings| settings.api_key_form.is_some()) {
        return;
    }
    let input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder("Paste a new API key (sk-ant-…)")
            .masked(true)
    });
    let enter = cx.subscribe_in(&input, window, |ws, _, event, window, cx| {
        if matches!(event, InputEvent::PressEnter { .. }) {
            set_api_key(ws, window, cx);
        }
    });
    if let Some(settings) = agent_settings_mut(ws) {
        settings.api_key_form = Some(ApiKeyForm {
            input,
            state: KeyState::Busy,
            error: None,
            _enter: enter,
        });
    }
    run_in_background(cx, |store| store.is_set(PROVIDER));
}

fn form_mut(ws: &mut CresoWorkspace) -> Option<&mut ApiKeyForm> {
    agent_settings_mut(ws)?.api_key_form.as_mut()
}

fn set_api_key(ws: &mut CresoWorkspace, window: &mut Window, cx: &mut Context<'_, CresoWorkspace>) {
    let Some(form) = form_mut(ws).filter(|form| form.state != KeyState::Busy) else {
        return;
    };
    let key = match ApiKey::new(&form.input.read(cx).value()) {
        Ok(key) => key,
        Err(err) => {
            form.error = Some(err.to_string());
            cx.notify();
            return;
        }
    };
    form.input
        .update(cx, |input, cx| input.set_value("", window, cx));
    form.state = KeyState::Busy;
    form.error = None;
    cx.notify();
    run_in_background(cx, move |store| store.store(PROVIDER, &key).map(|()| true));
}

fn clear_api_key(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    let Some(form) = form_mut(ws).filter(|form| form.state.can_clear()) else {
        return;
    };
    form.state = KeyState::Busy;
    form.error = None;
    cx.notify();
    run_in_background(cx, |store| store.clear(PROVIDER).map(|()| false));
}

/// Runs `job` on the credential store off the UI thread and shows whether a key is stored after.
fn run_in_background(
    cx: &Context<'_, CresoWorkspace>,
    job: impl FnOnce(&CredentialStore) -> Result<bool, AgentError> + Send + 'static,
) {
    cx.spawn(async move |this, cx| {
        let result = cx
            .background_executor()
            .spawn(async move {
                let store = CredentialStore::for_user().ok_or_else(|| {
                    AgentError::Unsupported(String::from("no configuration folder"))
                })?;
                job(&store)
            })
            .await;
        let _ = this.update(cx, |ws, cx| {
            super::api_key_choice::record_settings_result(&result, cx);
            let Some(form) = form_mut(ws) else {
                return;
            };
            match result {
                Ok(true) => form.state = KeyState::Stored,
                Ok(false) => form.state = KeyState::Missing,
                Err(err) => {
                    tracing::warn!(%err, "could not change the Claude Code API key");
                    form.error = Some(String::from("The API key could not be saved or read"));
                    form.state = KeyState::Unknown;
                }
            }
            cx.notify();
        });
    })
    .detach();
}

/// The API key row of the Claude Code card while the Agents page is open.
pub(super) fn render_api_key_block(
    ws: &CresoWorkspace,
    provider: ProviderId,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    if provider != PROVIDER {
        return None;
    }
    let ActiveModal::Settings(settings) = ws.modal.active.as_ref()? else {
        return None;
    };
    let form = settings.api_key_form.as_ref()?;
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    Some(
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .pt_2()
            .border_t_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child("API key"),
                    )
                    .child(div().text_xs().text_color(muted).child(form.state.label())),
            )
            .child(div().text_xs().text_color(muted).child(
                "Run chats on an Anthropic API key instead of a subscription sign-in: turn on \
                 “Use API key” for an account below. The key is stored in CresoEdit's private \
                 credential folder. The switch sets the default for new chats; each Claude chat \
                 can switch in its account menu.",
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(Input::new(&form.input).small()),
                    )
                    .child(
                        Button::new("claude-api-key-set")
                            .small()
                            .label("Set")
                            .on_click(cx.listener(|ws, _, window, cx| set_api_key(ws, window, cx))),
                    )
                    .children(form.state.can_clear().then(|| {
                        Button::new("claude-api-key-clear")
                            .small()
                            .label("Clear")
                            .on_click(cx.listener(|ws, _, _, cx| clear_api_key(ws, cx)))
                    })),
            )
            .children(
                form.error
                    .clone()
                    .map(|error| div().text_xs().text_color(theme.danger).child(error)),
            ),
    )
}

/// The "Use API key" switch on an account row of a provider with stored API keys.
pub(super) fn use_api_key_switch(
    idx: usize,
    profile: &AccountProfile,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Switch> {
    profile
        .provider
        .api_key_env_var()
        .filter(|_| !profile.is_ollama())?;
    let profile_id = profile.id.clone();
    // The thumb has the row's background color, so the theme's faint track alone hid the
    // switch while off.
    let track = cx.theme().muted_foreground.opacity(0.5);
    Some(
        Switch::new(("profile-api-key", (profile.provider as usize) * 100 + idx))
            .small()
            .checked(profile.use_api_key)
            .unchecked_color(track)
            .label("Use API key")
            .tooltip(
                "New chats on this account use the API key stored above. A chat can switch in \
                 its account menu.",
            )
            .on_change(cx.listener(move |ws, enabled, _, cx| {
                ws.set_profile_uses_api_key(&profile_id, *enabled, cx);
            })),
    )
}

#[cfg(test)]
mod tests {
    use super::KeyState;

    #[test]
    fn a_broken_or_stored_key_can_be_cleared_but_not_while_busy() {
        assert_eq!(KeyState::Stored.label(), "API key stored");
        assert_eq!(KeyState::Missing.label(), "No API key stored");
        assert!(KeyState::Stored.can_clear());
        assert!(KeyState::Unknown.can_clear());
        assert!(!KeyState::Missing.can_clear());
        assert!(!KeyState::Busy.can_clear());
    }
}
