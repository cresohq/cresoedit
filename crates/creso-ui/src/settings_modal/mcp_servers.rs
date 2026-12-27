//! Settings → MCP Servers: the user's own MCP servers for new agent chats.
//!
//! The list reads the config only. Saving writes the config and, off the UI thread, the secret
//! values ([`creso_core::user_mcp::UserMcpSecrets`]); new chats then get the servers through
//! [`crate::extension_mcp::user`].

mod form;

use creso_core::user_mcp::{UserMcpSecrets, UserMcpServer};
use gpui_kit::component::{
    ActiveTheme, Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputState, Textarea, TextareaState},
    switch::Switch,
};
use gpui_kit::{
    AppContext, Context, Div, Entity, FontWeight, ParentElement, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};

use self::form::{FormText, SecretPlan, parse, scope_label};
use super::SettingsModalState;
use super::section::{SettingsSection, settings_query_matches};
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

const SECTION_KEYWORDS: &[&str] = &["mcp", "model context protocol", "tools", "servers"];

/// Editor state of the MCP servers section.
#[derive(Default)]
pub(crate) struct McpServerSettings {
    editor: Option<McpServerEditor>,
}

struct McpServerEditor {
    /// The server being edited; `None` while adding one.
    original: Option<UserMcpServer>,
    key: Entity<InputState>,
    command: Entity<InputState>,
    args: Entity<TextareaState>,
    env: Entity<TextareaState>,
    secrets: Entity<TextareaState>,
    /// Project folder the server is limited to; `None` for every project.
    project: Option<String>,
    error: Option<String>,
    confirm_delete: bool,
}

fn editor_mut(ws: &mut CresoWorkspace) -> Option<&mut McpServerEditor> {
    match &mut ws.modal.active {
        Some(ActiveModal::Settings(settings)) => settings.mcp_servers.editor.as_mut(),
        _ => None,
    }
}

fn close_editor(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if let Some(ActiveModal::Settings(settings)) = &mut ws.modal.active {
        settings.mcp_servers.editor = None;
        settings.focus_handle.focus(window, cx);
    }
    cx.notify();
}

fn open_mcp_server_editor(
    ws: &mut CresoWorkspace,
    original: Option<UserMcpServer>,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let text = original.as_ref().map_or_default(FormText::of);
    let project = original.as_ref().and_then(|server| server.project.clone());
    let input = |value: String,
                 placeholder: &'static str,
                 window: &mut Window,
                 cx: &mut Context<'_, CresoWorkspace>| {
        cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(value)
        })
    };
    let area = |value: String,
                placeholder: &'static str,
                window: &mut Window,
                cx: &mut Context<'_, CresoWorkspace>| {
        cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder(placeholder)
                .default_value(value)
        })
    };
    let key = input(text.key, "postgres", window, cx);
    let command = input(text.command, "npx", window, cx);
    let args = area(
        text.args,
        "-y\n@modelcontextprotocol/server-postgres",
        window,
        cx,
    );
    let env = area(text.env, "PGHOST=localhost", window, cx);
    let secrets = area(text.secrets, "PGPASSWORD=…", window, cx);
    key.update(cx, |input, cx| input.focus(window, cx));
    let Some(ActiveModal::Settings(settings)) = &mut ws.modal.active else {
        return;
    };
    settings.mcp_servers.editor = Some(McpServerEditor {
        original,
        key,
        command,
        args,
        env,
        secrets,
        project,
        error: None,
        confirm_delete: false,
    });
    cx.notify();
}

fn save_mcp_server(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let servers = ws.config.user_mcp_servers.clone();
    let Some(editor) = editor_mut(ws) else {
        return;
    };
    let text = FormText {
        key: editor.key.read(cx).value().to_string(),
        command: editor.command.read(cx).value().to_string(),
        args: editor.args.read(cx).value().to_string(),
        env: editor.env.read(cx).value().to_string(),
        secrets: editor.secrets.read(cx).value().to_string(),
    };
    let original = editor.original.clone();
    let parsed = match parse(&text, editor.project.clone(), original.as_ref(), &servers) {
        Ok(parsed) => parsed,
        Err(error) => {
            editor.error = Some(error);
            cx.notify();
            return;
        }
    };
    let key = parsed.server.key.clone();
    let index = original
        .as_ref()
        .and_then(|original| servers.iter().position(|server| server.key == original.key));
    match index.and_then(|index| ws.config.user_mcp_servers.get_mut(index)) {
        Some(slot) => *slot = parsed.server,
        None => ws.config.user_mcp_servers.push(parsed.server),
    }
    close_editor(ws, window, cx);
    ws.persist_config_async(cx);
    ws.set_info(tr!(
        "settings.mcp_servers.saved_mcp_server_new_chats_get",
        key
    ));
    store_secrets(parsed.secrets, cx);
}

fn delete_mcp_server(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(editor) = editor_mut(ws) else {
        return;
    };
    let Some(key) = editor.original.as_ref().map(|server| server.key.clone()) else {
        return;
    };
    if !editor.confirm_delete {
        editor.confirm_delete = true;
        cx.notify();
        return;
    }
    ws.config
        .user_mcp_servers
        .retain(|server| server.key != key);
    close_editor(ws, window, cx);
    ws.persist_config_async(cx);
    ws.set_info(tr!("settings.mcp_servers.removed_mcp_server", key));
    let task = cx.background_executor().spawn(async move {
        if let Some(store) = UserMcpSecrets::for_user()
            && let Err(error) = store.remove_server(&key)
        {
            tracing::warn!(server = %key, %error, "could not delete the secrets of an MCP server");
        }
    });
    task.detach();
}

fn set_mcp_server_enabled(
    ws: &mut CresoWorkspace,
    key: &str,
    enabled: bool,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(server) = ws
        .config
        .user_mcp_servers
        .iter_mut()
        .find(|server| server.key == key)
    else {
        return;
    };
    if server.enabled == enabled {
        return;
    }
    server.enabled = enabled;
    ws.persist_config_async(cx);
    cx.notify();
}

fn set_mcp_server_scope(
    ws: &mut CresoWorkspace,
    project: Option<String>,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if let Some(editor) = editor_mut(ws) {
        editor.project = project;
        cx.notify();
    }
}

/// Stores, moves, and deletes the secrets of a saved server off the UI thread, then prepares the
/// servers again so new chats get the new values.
fn store_secrets(plan: SecretPlan, cx: &Context<'_, CresoWorkspace>) {
    let unchanged = plan.renamed_from.is_none() && plan.store.is_empty() && plan.remove.is_empty();
    if unchanged {
        return;
    }
    let task = cx
        .background_executor()
        .spawn(async move { apply_secret_plan(&plan) });
    cx.spawn(async move |weak, cx| {
        let result = task.await;
        let _ = weak.update(cx, |ws, cx| {
            if let Err(error) = result {
                tracing::warn!(%error, "could not store the secrets of an MCP server");
                ws.set_error(tr!(
                    "settings.mcp_servers.could_not_store_the_mcp_servers",
                    error
                ));
            }
            crate::extension_mcp::user::publish(ws, true, cx);
            cx.notify();
        });
    })
    .detach();
}

/// Blocking: runs on the background executor.
fn apply_secret_plan(plan: &SecretPlan) -> std::io::Result<()> {
    let Some(store) = UserMcpSecrets::for_user() else {
        return Err(std::io::Error::other("no configuration folder"));
    };
    if let Some(old) = &plan.renamed_from {
        for name in &plan.keep {
            if let Some(value) = store.read(old, name)? {
                store.store(&plan.key, name, &value)?;
            }
        }
        store.remove_server(old)?;
    } else {
        for name in &plan.remove {
            store.clear(&plan.key, name)?;
        }
    }
    for (name, value) in &plan.store {
        store.store(&plan.key, name, value)?;
    }
    Ok(())
}

/// The MCP servers section of Settings → MCP Servers.
pub(super) fn render_section(
    ws: &CresoWorkspace,
    settings: &SettingsModalState,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let mut section = SettingsSection::new(
        tr_key!("settings.mcp_servers.mcp_servers"),
        query,
        SECTION_KEYWORDS,
    );
    let servers = &ws.config.user_mcp_servers;
    let matches = section.query().is_empty()
        || servers
            .iter()
            .any(|server| settings_query_matches(section.query(), &[server.key.as_str()]));
    if !matches {
        return None;
    }
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let editor = settings.mcp_servers.editor.as_ref();
    let add = Button::new("settings-mcp-add")
        .small()
        .primary()
        .label(tr!("settings.mcp_servers.add_server"))
        .on_click(cx.listener(|this, _, window, cx| {
            open_mcp_server_editor(this, None, window, cx);
        }));
    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_xs()
                .text_color(muted)
                .child(tr!(
                    "settings.mcp_servers.stdio_mcp_servers_new_agent_chats"
                )),
        )
        .when(editor.is_none(), |row| {
            row.child(div().flex_shrink_0().child(add))
        });
    let mut card = div().flex().flex_col().gap_2().child(header);
    if let Some(editor) = editor {
        card = card.child(render_editor(ws, editor, cx));
    } else if servers.is_empty() {
        card = card.child(
            div()
                .px_2p5()
                .py_2()
                .rounded_md()
                .bg(theme.sidebar)
                .text_xs()
                .text_color(muted)
                .child(tr!("settings.mcp_servers.no_mcp_servers_yet")),
        );
    } else {
        card = card.children(
            servers
                .iter()
                .enumerate()
                .map(|(index, server)| render_row(index, server, cx)),
        );
    }
    section.child(card);
    section.finish(muted)
}

fn render_row(index: usize, server: &UserMcpServer, cx: &Context<'_, CresoWorkspace>) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let invalid = server.validate().err();
    let command = std::iter::once(server.command.as_str())
        .chain(server.args.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join(" ");
    let key = server.key.clone();
    let switch = Switch::new(("settings-mcp-enabled", index))
        .small()
        .checked(server.enabled)
        .accessibility_label(tr!(
            "settings.mcp_servers.give_new_chats_the_mcp_server",
            key = server.key
        ))
        .on_change(cx.listener(move |this, enabled, _, cx| {
            set_mcp_server_enabled(this, &key, *enabled, cx);
        }));
    let editing = server.clone();
    let edit = Button::new(("settings-mcp-edit", index))
        .small()
        .label(tr!("common.edit"))
        .on_click(cx.listener(move |this, _, window, cx| {
            open_mcp_server_editor(this, Some(editing.clone()), window, cx);
        }));
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .px_2p5()
        .py_1p5()
        .rounded_md()
        .bg(theme.sidebar)
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
                                .font_family(theme.mono_font_family.clone())
                                .child(server.key.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(scope_label(server.project.as_deref())),
                        ),
                )
                .child(div().text_xs().text_color(muted).truncate().child(command))
                .children(invalid.map(|error| {
                    div()
                        .text_xs()
                        .text_color(theme.danger)
                        .child(error.to_string())
                })),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .flex_shrink_0()
                .child(edit)
                .child(switch),
        )
}

fn delete_button(editor: &McpServerEditor, cx: &Context<'_, CresoWorkspace>) -> Button {
    Button::new("settings-mcp-delete")
        .small()
        .danger()
        .label(if editor.confirm_delete {
            tr!("settings.shared.confirm_removal")
        } else {
            tr!("common.remove")
        })
        .on_click(cx.listener(|this, _, window, cx| delete_mcp_server(this, window, cx)))
}

fn render_editor(
    ws: &CresoWorkspace,
    editor: &McpServerEditor,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let editing = editor.original.is_some();
    let label = |text: &'static str| div().text_xs().text_color(muted).child(text);
    // Scope choices: every project, the open project, and the project the server is limited to.
    let open_project = crate::workspace::extension_settings_root(ws);
    let mut scopes: Vec<Option<String>> = vec![None];
    for project in [
        open_project,
        editor.original.as_ref().and_then(|s| s.project.clone()),
    ]
    .into_iter()
    .flatten()
    {
        if !scopes.contains(&Some(project.clone())) {
            scopes.push(Some(project));
        }
    }
    let scope_buttons = scopes.into_iter().enumerate().map(|(index, scope)| {
        let selected = scope == editor.project;
        let button = Button::new(("settings-mcp-scope", index))
            .small()
            .label(scope_label(scope.as_deref()))
            .on_click(cx.listener(move |this, _, _, cx| {
                set_mcp_server_scope(this, scope.clone(), cx);
            }));
        if selected { button.primary() } else { button }
    });
    let cancel = Button::new("settings-mcp-cancel")
        .small()
        .label(tr!("common.cancel"))
        .on_click(cx.listener(|this, _, window, cx| close_editor(this, window, cx)));
    let save = Button::new("settings-mcp-save")
        .small()
        .primary()
        .label(tr!("settings.shared.save_server"))
        .on_click(cx.listener(|this, _, window, cx| save_mcp_server(this, window, cx)));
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
                    tr!("settings.mcp_servers.edit_mcp_server")
                } else {
                    tr!("settings.mcp_servers.new_mcp_server")
                }),
        )
        .child(label(tr!(
            "settings.mcp_servers.name_lowercase_letters_digits"
        )))
        .child(Input::new(&editor.key))
        .child(label(tr!(
            "settings.mcp_servers.command_absolute_path_or_a_name"
        )))
        .child(Input::new(&editor.command))
        .child(label(tr!("settings.mcp_servers.arguments_one_per_line")))
        .child(Textarea::new(&editor.args))
        .child(label(tr!(
            "settings.mcp_servers.environment_variables_one_name_value"
        )))
        .child(Textarea::new(&editor.env))
        .child(label(tr!(
            "settings.mcp_servers.secret_variables_one_name_value_per"
        )))
        .child(Textarea::new(&editor.secrets))
        .child(label(tr!("settings.mcp_servers.use_in")))
        .child(div().flex().flex_wrap().gap_2().children(scope_buttons))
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
                .when(editing, |row| row.child(delete_button(editor, cx)))
                .child(div().flex_1())
                .child(cancel)
                .child(save),
        )
}
