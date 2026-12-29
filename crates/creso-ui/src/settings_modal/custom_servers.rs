//! Settings → Providers: the user's own OpenAI-compatible servers (LM Studio, llama.cpp, …).
//! Every server adds an account to the agents that can use one. The servers are asked for their
//! models off the UI thread when the page opens, after a change, and on **Check again**, never
//! on a timer. API keys go to the credential store and are never shown again.

mod status;

use std::collections::BTreeMap;

use creso_agents::{
    AgentError, ApiKey, CredentialStore, CustomServer, LLAMA_CPP_BASE_URL, LM_STUDIO_BASE_URL,
    check_server,
};
use creso_kit::component::{
    ActiveTheme as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
};
use creso_kit::{
    AppContext as _, Context, Div, Entity, FontWeight, ParentElement as _, SharedString,
    Styled as _, Subscription, Window, div, prelude::FluentBuilder as _, px,
};

use self::status::{ServerStatus, agents_line};
use super::section::{SettingsSection, settings_names_match, settings_query_matches};
use crate::workspace::CresoWorkspace;

const TITLE: creso_i18n::Key = tr_key!("settings.custom_servers.custom_servers");
/// Search words of the section.
const KEYWORDS: &[&str] = &[
    "custom",
    "server",
    "openai",
    "compatible",
    "anthropic",
    "lm studio",
    "lmstudio",
    "llama.cpp",
    "llama-server",
    "unsloth",
    "vllm",
    "local",
    "models",
    "offline",
    "llm",
    "api key",
    "url",
];
/// Name and address the "Add" buttons fill in.
fn presets() -> [(&'static str, &'static str, &'static str); 3] {
    [
        ("LM Studio", "LM Studio", LM_STUDIO_BASE_URL),
        ("llama.cpp", "llama.cpp", LLAMA_CPP_BASE_URL),
        (tr!("settings.custom_servers.other_server"), "", ""),
    ]
}

/// State of the custom servers section while Settings is open.
#[derive(Default)]
pub(crate) struct CustomServerSettings {
    editor: Option<ServerEditor>,
    /// Status per server ID; a server without one was not asked yet.
    statuses: BTreeMap<String, ServerStatus>,
    /// Number of the last check.
    checks: u64,
}

struct ServerEditor {
    /// The server being edited; `None` while adding one.
    original: Option<CustomServer>,
    name: Entity<InputState>,
    address: Entity<InputState>,
    key: Entity<InputState>,
    /// Delete the stored key on save.
    remove_key: bool,
    error: Option<String>,
    confirm_delete: bool,
    _enter: Vec<Subscription>,
}

/// Whether a settings search for `query` shows the section (then its servers are checked).
pub(super) fn section_visible(query: &str) -> bool {
    let query = query.trim().to_lowercase();
    !query.is_empty()
        && (settings_names_match(&query, &[tr_key!("settings.shared.providers"), TITLE])
            || settings_query_matches(&query, KEYWORDS))
}

/// Asks the servers that were not asked since Settings opened. Does nothing without servers.
pub(crate) fn open_settings_page(ws: &mut CresoWorkspace, cx: &Context<'_, CresoWorkspace>) {
    let Some(settings) = settings_mut(ws) else {
        return;
    };
    let known: Vec<String> = settings.statuses.keys().cloned().collect();
    let servers = ws.chat().agent_state(cx).profiles.custom_servers.clone();
    for server in servers.into_iter().filter(|s| !known.contains(&s.id)) {
        check(ws, server, cx);
    }
}

fn settings_mut(ws: &mut CresoWorkspace) -> Option<&mut CustomServerSettings> {
    ws.modal
        .settings_mut()
        .map(|settings| &mut settings.custom_servers)
}

/// Lists the models of `server` off the UI thread and shows the result in its row.
fn check(ws: &mut CresoWorkspace, server: CustomServer, cx: &Context<'_, CresoWorkspace>) {
    let Some(settings) = settings_mut(ws) else {
        return;
    };
    settings.checks += 1;
    let status = ServerStatus::Checking(settings.checks);
    settings.statuses.insert(server.id.clone(), status.clone());
    cx.spawn(async move |this, cx| {
        let asked = server.clone();
        let result = cx
            .background_executor()
            .spawn(async move { ask(&asked) })
            .await;
        let _ = this.update(cx, |ws, cx| {
            if let Ok(check) = &result
                && ws.chat().update_agent_state(cx, |agents| {
                    let profiles = &mut agents.profiles;
                    profiles.set_custom_server_apis(&server.id, &server.base_url, check)
                })
            {
                ws.with_chat(cx, |chat, cx| chat.persist_agent_profiles_async(cx));
            }
            // A newer check (or the removal of the server) replaced this one.
            let Some(slot) = settings_mut(ws)
                .and_then(|settings| settings.statuses.get_mut(&server.id))
                .filter(|slot| **slot == status)
            else {
                return;
            };
            *slot = match result {
                Ok(check) => ServerStatus::Ready(check),
                Err(err) => ServerStatus::Failed(err.to_string()),
            };
            cx.notify();
        });
    })
    .detach();
}

/// Blocking: runs on the background executor.
fn ask(server: &CustomServer) -> Result<creso_agents::ServerCheck, AgentError> {
    let key = if server.has_api_key {
        credentials()?.read_server(&server.id)?
    } else {
        None
    };
    check_server(&server.name, &server.base_url, key.as_ref())
}

fn credentials() -> Result<CredentialStore, AgentError> {
    CredentialStore::for_user().ok_or_else(|| {
        AgentError::CustomServer(String::from(tr!(
            "settings.custom_servers.there_is_no_configuration_folder"
        )))
    })
}

fn open_editor(
    ws: &mut CresoWorkspace,
    original: Option<CustomServer>,
    (name, address): (&str, &str),
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let mut input = |placeholder: &'static str, value: &str, masked: bool| {
        let value = value.to_owned();
        let state = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(value)
                .masked(masked)
        });
        let enter = cx.subscribe_in(&state, window, |ws, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                save(ws, window, cx);
            }
        });
        (state, enter)
    };
    let has_key = original.as_ref().is_some_and(|server| server.has_api_key);
    let (name_input, name_enter) = input("Workstation", name, false);
    let (address_input, address_enter) = input(LM_STUDIO_BASE_URL, address, false);
    let key_placeholder = if has_key {
        tr!("settings.custom_servers.saved_enter_a_new_key_to")
    } else {
        tr!("settings.custom_servers.only_if_the_server_asks_for")
    };
    let (key, key_enter) = input(key_placeholder, "", true);
    name_input.update(cx, |input, cx| input.focus(window, cx));
    let Some(settings) = settings_mut(ws) else {
        return;
    };
    settings.editor = Some(ServerEditor {
        original,
        name: name_input,
        address: address_input,
        key,
        remove_key: false,
        error: None,
        confirm_delete: false,
        _enter: vec![name_enter, address_enter, key_enter],
    });
    cx.notify();
}

fn close_editor(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if let Some(settings) = ws.modal.settings_mut() {
        settings.custom_servers.editor = None;
        settings.focus_handle.focus(window, cx);
    }
    cx.notify();
}

fn save(ws: &mut CresoWorkspace, window: &mut Window, cx: &mut Context<'_, CresoWorkspace>) {
    let Some(editor) = settings_mut(ws).and_then(|settings| settings.editor.as_ref()) else {
        return;
    };
    let id = editor.original.as_ref().map(|server| server.id.clone());
    let name = editor.name.read(cx).value();
    let address = editor.address.read(cx).value();
    let typed_key = editor.key.read(cx).value();
    let remove_key = editor.remove_key;
    let saved = if typed_key.trim().is_empty() {
        Ok(None)
    } else {
        ApiKey::new(&typed_key).map(Some)
    }
    .and_then(|key| {
        ws.chat()
            .update_agent_state(cx, |agents| {
                let profiles = &mut agents.profiles;
                profiles.save_custom_server(id.as_deref(), &name, &address)
            })
            .map(|id| (id, key))
    });
    let (id, key) = match saved {
        Ok(saved) => saved,
        Err(err) => {
            if let Some(editor) = settings_mut(ws).and_then(|settings| settings.editor.as_mut()) {
                editor.error = Some(err.to_string());
            }
            cx.notify();
            return;
        }
    };
    close_editor(ws, window, cx);
    ws.with_chat(cx, |chat, cx| chat.persist_agent_profiles_async(cx));
    match (key, remove_key) {
        (Some(key), _) => change_key(ws, id, Some(key), cx),
        (None, true) => change_key(ws, id, None, cx),
        (None, false) => check_id(ws, &id, cx),
    }
}

fn check_id(ws: &mut CresoWorkspace, id: &str, cx: &Context<'_, CresoWorkspace>) {
    let server = ws
        .chat()
        .agent_state(cx)
        .profiles
        .custom_server(id)
        .cloned();
    if let Some(server) = server {
        check(ws, server, cx);
    }
}

/// Stores `key` as the key of the server `id` (or deletes the stored one) off the UI thread,
/// then checks the server.
fn change_key(
    ws: &mut CresoWorkspace,
    id: String,
    key: Option<ApiKey>,
    cx: &Context<'_, CresoWorkspace>,
) {
    if let Some(settings) = settings_mut(ws) {
        settings.checks += 1;
        let status = ServerStatus::Checking(settings.checks);
        settings.statuses.insert(id.clone(), status);
    }
    let has_key = key.is_some();
    let target = id.clone();
    let task = cx.background_executor().spawn(async move {
        let store = credentials()?;
        key.as_ref().map_or_else(
            || store.clear_server(&target),
            |key| store.store_server(&target, key),
        )
    });
    cx.spawn(async move |this, cx| {
        let result = task.await;
        let _ = this.update(cx, |ws, cx| {
            if let Err(err) = result {
                tracing::warn!(server = %id, %err, "could not change the API key of a custom server");
                if let Some(settings) = settings_mut(ws) {
                    let message = String::from(tr!("settings.custom_servers.the_api_key_could_not_be"));
                    settings.statuses.insert(id, ServerStatus::Failed(message));
                }
                cx.notify();
                return;
            }
            if ws.chat().update_agent_state(cx, |agents| {
                agents.profiles.set_custom_server_has_key(&id, has_key)
            }) {
                ws.with_chat(cx, |chat, cx| chat.persist_agent_profiles_async(cx));
            }
            check_id(ws, &id, cx);
            cx.notify();
        });
    })
    .detach();
}

/// Removes the edited server on the second click, together with its stored key.
fn delete(ws: &mut CresoWorkspace, window: &mut Window, cx: &mut Context<'_, CresoWorkspace>) {
    let Some(editor) = settings_mut(ws).and_then(|settings| settings.editor.as_mut()) else {
        return;
    };
    let Some(id) = editor.original.as_ref().map(|server| server.id.clone()) else {
        return;
    };
    if !editor.confirm_delete {
        editor.confirm_delete = true;
        cx.notify();
        return;
    }
    if let Some(settings) = settings_mut(ws) {
        settings.statuses.remove(&id);
    }
    if ws
        .chat()
        .update_agent_state(cx, |agents| agents.profiles.remove_custom_server(&id))
    {
        ws.with_chat(cx, |chat, cx| chat.persist_agent_profiles_async(cx));
    }
    close_editor(ws, window, cx);
    cx.background_executor()
        .spawn(async move {
            if let Err(err) = credentials().and_then(|store| store.clear_server(&id)) {
                tracing::warn!(server = %id, %err, "could not delete the API key of a custom server");
            }
        })
        .detach();
}

/// The "Custom servers" section of Settings → Providers.
pub(crate) fn render_section(
    ws: &CresoWorkspace,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let settings = ws.modal.settings()?;
    let mut section = SettingsSection::new(TITLE, query, KEYWORDS);
    let servers = &ws.chat().agent_state(cx).profiles.custom_servers;
    let matches = section.query().is_empty()
        || servers
            .iter()
            .any(|server| settings_query_matches(section.query(), &[server.name.as_str()]));
    if !matches {
        return None;
    }
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let mut card = div().flex().flex_col().gap_2().child(
        div()
            .text_xs()
            .text_color(muted)
            .child(tr!("settings.custom_servers.run_chats_on_your_own_openai")),
    );
    let state = &settings.custom_servers;
    if let Some(editor) = &state.editor {
        card = card.child(render_editor(editor, cx));
    } else {
        card = card
            .children(
                servers
                    .iter()
                    .enumerate()
                    .map(|(index, server)| render_row(ws, index, server, state, cx)),
            )
            .child(render_add_buttons(cx));
    }
    section.child(card);
    section.finish(muted)
}

/// One "Add" button per preset.
fn render_add_buttons(cx: &Context<'_, CresoWorkspace>) -> Div {
    let buttons = presets()
        .into_iter()
        .enumerate()
        .map(|(index, (label, name, address))| {
            Button::new(("settings-server-add", index))
                .small()
                .label(format!("+ {label}"))
                .on_click(cx.listener(move |ws, _, window, cx| {
                    open_editor(ws, None, (name, address), window, cx);
                }))
        });
    div().flex().flex_wrap().gap_2().children(buttons)
}

fn render_row(
    ws: &CresoWorkspace,
    index: usize,
    server: &CustomServer,
    state: &CustomServerSettings,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let status = state.statuses.get(&server.id);
    let checked = server.clone();
    let check_again = Button::new(("settings-server-check", index))
        .small()
        .label(tr!("settings.custom_servers.check_again"))
        .on_click(cx.listener(move |ws, _, _, cx| {
            check(ws, checked.clone(), cx);
            cx.notify();
        }));
    let edited = server.clone();
    let edit = Button::new(("settings-server-edit", index))
        .small()
        .label(tr!("common.edit"))
        .on_click(cx.listener(move |ws, _, window, cx| {
            let text = (edited.name.as_str(), edited.base_url.as_str());
            open_editor(ws, Some(edited.clone()), text, window, cx);
        }));
    let address = if server.has_api_key {
        tr!(
            "settings.custom_servers.api_key_saved",
            base_url = server.base_url
        )
    } else {
        server.base_url.clone()
    };
    let buttons = div().flex().gap_2().child(check_again).child(edit);
    let line = |text: SharedString| div().px_2p5().text_xs().text_color(muted).child(text);
    // The status stands below the shared row and wraps at the full width.
    div()
        .flex()
        .flex_col()
        .gap_1()
        .pb_1p5()
        .rounded_md()
        .bg(theme.sidebar)
        .child(ws.render_setting_row(server.name.clone(), address, buttons, cx))
        .children(status.map(|status| {
            line(status.describe().into())
                .when(status.is_failed(), |line| line.text_color(theme.danger))
        }))
        .child(line(
            agents_line(server.responses_api, server.messages_api).into(),
        ))
}

fn render_editor(editor: &ServerEditor, cx: &Context<'_, CresoWorkspace>) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let editing = editor.original.is_some();
    let has_key = editor.original.as_ref().is_some_and(|s| s.has_api_key);
    let label = |text: &'static str| div().text_xs().text_color(muted).child(text);
    let remove_key = Button::new("settings-server-remove-key")
        .small()
        .label(if editor.remove_key {
            tr!("settings.custom_servers.keep_key")
        } else {
            tr!("settings.custom_servers.remove_key")
        })
        .on_click(cx.listener(|ws, _, _, cx| {
            if let Some(editor) = settings_mut(ws).and_then(|settings| settings.editor.as_mut()) {
                editor.remove_key = !editor.remove_key;
                cx.notify();
            }
        }));
    let delete = Button::new("settings-server-delete")
        .small()
        .danger()
        .label(if editor.confirm_delete {
            tr!("settings.shared.confirm_removal")
        } else {
            tr!("settings.custom_servers.remove_server")
        })
        .on_click(cx.listener(|ws, _, window, cx| delete(ws, window, cx)));
    let cancel = Button::new("settings-server-cancel")
        .small()
        .label(tr!("common.cancel"))
        .on_click(cx.listener(|ws, _, window, cx| close_editor(ws, window, cx)));
    let save = Button::new("settings-server-save")
        .small()
        .primary()
        .label(tr!("settings.shared.save_server"))
        .on_click(cx.listener(|ws, _, window, cx| save(ws, window, cx)));
    let key_note = if editor.remove_key {
        tr!("settings.custom_servers.the_saved_key_is_deleted_when")
    } else {
        tr!("settings.custom_servers.stored_in_cresoedits_private")
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.sidebar)
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(if editing {
                    tr!("settings.custom_servers.edit_custom_server")
                } else {
                    tr!("settings.custom_servers.new_custom_server")
                }),
        )
        .child(label(tr!(
            "settings.custom_servers.name_shown_in_the_account_menu"
        )))
        .child(Input::new(&editor.name).small())
        .child(label(tr!("settings.custom_servers.address")))
        .child(Input::new(&editor.address).small())
        .child(label(tr!("settings.custom_servers.api_key_optional")))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(Input::new(&editor.key).small()),
                )
                .when(has_key, |row| row.child(remove_key)),
        )
        .child(label(key_note))
        .children(
            editor
                .error
                .clone()
                .map(|error| div().text_xs().text_color(theme.danger).child(error)),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .items_center()
                .when(editing, |row| row.child(delete))
                .child(div().flex_1())
                .child(cancel)
                .child(save),
        )
}

#[cfg(test)]
mod tests {
    use super::{presets, section_visible};
    use creso_agents::normalize_base_url;

    #[test]
    fn searches_for_the_section_check_its_servers() {
        for query in [
            "LM Studio",
            "llama.cpp",
            "custom serv",
            "providers",
            "Unsloth",
        ] {
            assert!(section_visible(query), "{query}");
        }
        for query in ["", "agents", "font size"] {
            assert!(!section_visible(query), "{query}");
        }
    }

    #[test]
    fn presets_fill_in_usable_addresses() {
        for (label, name, address) in presets() {
            assert_eq!(name.is_empty(), address.is_empty(), "{label}");
            assert!(
                address.is_empty() || normalize_base_url(address).is_ok(),
                "{label}"
            );
        }
    }
}
