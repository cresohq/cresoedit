//! Settings → Providers: the stored Claude Code API key (Set / Replace / Remove key) and the "Use API key" switch
//! on each Claude Code account. The form is created when the Claude Code card (or a search showing it)
//! opens and lives until Settings closes; the key is read and written off the UI thread and
//! never shown.

use creso_agents::{AccountProfile, AgentError, ApiKey, CredentialStore, ProviderId};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
    switch::Switch,
};
use gpui_kit::{
    AppContext as _, Context, Div, Entity, ParentElement as _, Styled as _, Subscription, Window,
    div, prelude::FluentBuilder as _, px,
};

mod key_state;

use self::key_state::{KeyState, KeyTone, REMOVE_DETAIL};
use super::account_login::agent_settings_mut;
use crate::modals::ActiveModal;
use crate::settings_modal::setting_row_layout;
use crate::workspace::CresoWorkspace;

/// The provider whose API key the Claude Code card manages.
const PROVIDER: ProviderId = ProviderId::Claude;

pub(crate) struct ApiKeyForm {
    input: Entity<InputState>,
    /// What the last read or write found.
    state: KeyState,
    /// A read, store, or delete is running; Set/Replace and Remove wait for it.
    busy: bool,
    error: Option<String>,
    _enter: Subscription,
}

/// Creates the form when the Claude Code card opens and reads whether a key is stored.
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
            .placeholder(KeyState::Missing.placeholder())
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
            state: KeyState::Missing,
            busy: true,
            error: None,
            _enter: enter,
        });
    }
    run_in_background(window, cx, |store| store.is_set(PROVIDER));
}

fn form_mut(ws: &mut CresoWorkspace) -> Option<&mut ApiKeyForm> {
    agent_settings_mut(ws)?.api_key_form.as_mut()
}

fn set_api_key(ws: &mut CresoWorkspace, window: &mut Window, cx: &mut Context<'_, CresoWorkspace>) {
    let Some(form) = form_mut(ws).filter(|form| !form.busy) else {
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
    form.busy = true;
    form.error = None;
    cx.notify();
    run_in_background(window, cx, move |store| {
        store.store(PROVIDER, &key).map(|()| true)
    });
}

/// Asks for confirmation, then deletes the stored key.
fn remove_api_key(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if !form_mut(ws).is_some_and(|form| !form.busy && form.state.can_remove()) {
        return;
    }
    let answer = crate::modals::ConfirmDialog::new("remove-claude-api-key", "Remove the API key?")
        .detail(REMOVE_DETAIL)
        .secondary("Cancel")
        .danger("Remove key")
        .open(window, cx);
    cx.spawn_in(window, async move |this, cx| {
        if answer.await != Some(1) {
            return;
        }
        let _ = this.update_in(cx, |ws, window, cx| {
            let Some(form) = form_mut(ws).filter(|form| !form.busy && form.state.can_remove())
            else {
                return;
            };
            form.busy = true;
            form.error = None;
            cx.notify();
            run_in_background(window, cx, |store| store.clear(PROVIDER).map(|()| false));
        });
    })
    .detach();
}

/// Runs `job` on the credential store off the UI thread and shows whether a key is stored after.
fn run_in_background(
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
    job: impl FnOnce(&CredentialStore) -> Result<bool, AgentError> + Send + 'static,
) {
    cx.spawn_in(window, async move |this, cx| {
        let result = cx
            .background_executor()
            .spawn(async move {
                let store = CredentialStore::for_user().ok_or_else(|| {
                    AgentError::Unsupported(String::from("no configuration folder"))
                })?;
                job(&store)
            })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            super::api_key_choice::record_settings_result(&result, cx);
            let Some(form) = form_mut(ws) else {
                return;
            };
            form.busy = false;
            form.state = match result {
                Ok(true) => KeyState::Stored,
                Ok(false) => KeyState::Missing,
                Err(err) => {
                    tracing::warn!(%err, "could not change the Claude Code API key");
                    form.error = Some(String::from("The API key could not be saved or read"));
                    KeyState::Unknown
                }
            };
            let placeholder = form.state.placeholder();
            form.input.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx);
            });
            cx.notify();
        });
    })
    .detach();
}

/// The API key row of the Claude Code card while the Claude Code card is open.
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
    let (busy, state) = (form.busy, form.state);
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
                    .text_xs()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child("API key"),
            )
            .child(render_status(state, busy, cx))
            .child(div().text_xs().text_color(muted).child(
                "Run chats on an Anthropic API key instead of a subscription sign-in: turn on \
                 “Use API key” for an account below. The key is stored in CresoEdit's private \
                 credential folder. The switch sets the default for new chats; each Claude chat \
                 can switch in its account menu.",
            ))
            .child(
                setting_row_layout(
                    div().child(Input::new(&form.input).small()),
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_1p5()
                        .child(
                            Button::new("claude-api-key-set")
                                .small()
                                .label(state.confirm_label())
                                .disabled(busy)
                                .on_click(
                                    cx.listener(|ws, _, window, cx| set_api_key(ws, window, cx)),
                                ),
                        )
                        .children(state.can_remove().then(|| {
                            Button::new("claude-api-key-remove")
                                .small()
                                .danger()
                                .outline()
                                .label("Remove key")
                                .disabled(busy)
                                .on_click(
                                    cx.listener(|ws, _, window, cx| remove_api_key(ws, window, cx)),
                                )
                        })),
                )
                .gap_x_1p5(),
            )
            .children(
                form.error
                    .clone()
                    .map(|error| div().text_xs().text_color(theme.danger).child(error)),
            ),
    )
}

/// The status line under the heading: a fixed-height row, so "Checking…" does not move the
/// rows below it.
fn render_status(state: KeyState, busy: bool, cx: &Context<'_, CresoWorkspace>) -> Div {
    let theme = cx.theme();
    let tone = state.tone(busy);
    let (icon, color) = match tone {
        KeyTone::Saved => (Some(IconName::CircleCheck), theme.success),
        KeyTone::Warning => (Some(IconName::TriangleAlert), theme.warning),
        KeyTone::Neutral => (None, theme.muted_foreground),
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .h(px(18.0))
        .text_xs()
        .text_color(color)
        .when(tone != KeyTone::Neutral, |row| {
            row.font_weight(gpui_kit::FontWeight::MEDIUM)
        })
        .children(icon.map(|icon| Icon::new(icon).xsmall().text_color(color)))
        .child(state.status(busy))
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
        .filter(|_| !profile.is_model_server())?;
    let profile_id = profile.id.clone();
    // The thumb has the row's background color, so the theme's faint track alone hid the
    // switch while off.
    let track = cx.theme().muted_foreground.opacity(0.5);
    Some(
        Switch::new(("profile-api-key", (profile.provider as usize) * 100 + idx))
            .small()
            // In a very narrow card the label is cut off instead of leaving the row.
            .min_w(px(0.0))
            .whitespace_nowrap()
            .text_ellipsis()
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
