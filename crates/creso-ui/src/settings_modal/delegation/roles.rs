//! Assignment buttons and the inline editor for custom roles.
use crate::modals::ActiveModal;
use crate::settings_modal::{
    SettingsModalState,
    section::{SettingsSection, settings_query_matches},
};
use crate::workspace::CresoWorkspace;
use creso_core::agent_delegation::{
    AgentDelegationSettings, BUILTIN_ROLES, DelegationRole, DelegationTarget, MAX_ROLES,
};
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputState},
    switch::Switch,
};
use gpui_kit::{
    AppContext, Context, Div, Entity, ParentElement, Styled, Window, div,
    prelude::FluentBuilder as _,
};

pub(crate) struct RoleEditor {
    original: Option<String>,
    name: Entity<InputState>,
    description: Entity<InputState>,
    read_only: bool,
    error: Option<&'static str>,
    confirm_delete: bool,
}

pub(super) fn toggles(
    settings: &AgentDelegationSettings,
    index: usize,
    target: &DelegationTarget,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let full = target.roles.len() >= MAX_ROLES;
    let mut buttons = div().flex().flex_wrap().items_center().gap_1();
    for (name, description, read_only) in settings.target_roles(target) {
        let set = target.roles.iter().any(|known| known == name);
        let tag = name.to_owned();
        let button = Button::new(format!("settings-delegation-role-{index}-{name}"))
            .xsmall()
            .label(tag.clone())
            .disabled(!set && full)
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(target) = this.config.agent_delegation.targets.get_mut(index) {
                    target.toggle_role(&tag);
                    this.persist_config_async(cx);
                    cx.notify();
                }
            }));
        let button = if read_only {
            button.tooltip(tr!("settings.roles.read_only_2", description))
        } else if description.is_empty() {
            button
        } else {
            button.tooltip(description.to_owned())
        };
        buttons = buttons.child(if set {
            button.primary()
        } else {
            button.ghost()
        });
    }
    buttons.when(full, |row| {
        row.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(tr!(
                    "settings.roles.up_to_roles_per_agent",
                    max_roles = MAX_ROLES
                )),
        )
    })
}

pub(super) fn render_section(
    ws: &CresoWorkspace,
    modal: &SettingsModalState,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let mut section = SettingsSection::new(tr_key!("settings.roles.roles"), query, super::KEYWORDS);
    let roles = &ws.config.agent_delegation.roles;
    if !settings_query_matches(
        section.query(),
        &["custom roles", "read-only", "read only", "tags"],
    ) && !BUILTIN_ROLES
        .iter()
        .any(|&(name, _, _)| settings_query_matches(section.query(), &[name]))
        && !roles
            .iter()
            .any(|role| settings_query_matches(section.query(), &[&role.name]))
    {
        return None;
    }
    for &(name, description, read_only) in BUILTIN_ROLES {
        section.child(ws.render_setting_row(name, description, access_label(read_only, cx), cx));
    }
    let mut editor = modal.role_editor.as_ref();
    for role in roles {
        if let Some(active) = editor
            && active.original.as_deref() == Some(&role.name)
        {
            section.child(render_editor(active, cx));
            editor = None;
            continue;
        }
        let editing = role.clone();
        let edit = Button::new(format!("delegation-role-edit-{}", role.name))
            .xsmall()
            .outline()
            .label(tr!("common.edit"))
            .disabled(modal.role_editor.is_some())
            .on_click(cx.listener(move |ws, _, window, cx| open(ws, Some(&editing), window, cx)));
        let actions = div()
            .flex()
            .gap_2()
            .items_center()
            .child(access_label(role.read_only, cx))
            .child(edit);
        section.child(ws.render_setting_row(&role.name, &role.description, actions, cx));
    }
    if let Some(editor) = editor {
        section.child(render_editor(editor, cx));
    } else if modal.role_editor.is_none() {
        section.child(
            Button::new("delegation-role-add")
                .small()
                .outline()
                .label(tr!("settings.roles.add_role"))
                .on_click(cx.listener(|ws, _, window, cx| open(ws, None, window, cx))),
        );
    }
    section.finish(cx.theme().muted_foreground)
}

fn access_label(read_only: bool, cx: &Context<'_, CresoWorkspace>) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .when(read_only, |label| {
            label.child(tr!("settings.roles.read_only"))
        })
}

fn open(
    ws: &mut CresoWorkspace,
    role: Option<&DelegationRole>,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(ActiveModal::Settings(settings)) = &mut ws.modal.active else {
        return;
    };
    let original = role.map(|role| role.name.clone());
    let name = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder("audit")
            .default_value(original.clone().unwrap_or_default())
    });
    let description = cx.new(|cx| {
        InputState::new(window, cx)
            .localized_placeholder(
                || tr!("settings.roles.check_changes_against_the_project"),
                window,
                cx,
            )
            .default_value(role.map_or_default(|role| role.description.clone()))
    });
    name.update(cx, |input, cx| input.focus(window, cx));
    settings.role_editor = Some(RoleEditor {
        original,
        name,
        description,
        read_only: role.is_some_and(|role| role.read_only),
        error: None,
        confirm_delete: false,
    });
    cx.notify();
}

fn close(ws: &mut CresoWorkspace, window: &mut Window, cx: &mut Context<'_, CresoWorkspace>) {
    if let Some(ActiveModal::Settings(settings)) = &mut ws.modal.active {
        settings.role_editor = None;
        settings.focus_handle.focus(window, cx);
        cx.notify();
    }
}

fn save(ws: &mut CresoWorkspace, window: &mut Window, cx: &mut Context<'_, CresoWorkspace>) {
    let Some(ActiveModal::Settings(settings)) = &mut ws.modal.active else {
        return;
    };
    let Some(editor) = &mut settings.role_editor else {
        return;
    };
    let role = DelegationRole {
        name: editor.name.read(cx).value().to_string(),
        description: editor.description.read(cx).value().to_string(),
        read_only: editor.read_only,
    };
    if let Err(error) = ws
        .config
        .agent_delegation
        .save_role(editor.original.as_deref(), role)
    {
        editor.error = Some(error);
        cx.notify();
        return;
    }
    close(ws, window, cx);
    ws.persist_config_async(cx);
}

fn remove(ws: &mut CresoWorkspace, window: &mut Window, cx: &mut Context<'_, CresoWorkspace>) {
    let Some(ActiveModal::Settings(settings)) = &mut ws.modal.active else {
        return;
    };
    let Some(editor) = &mut settings.role_editor else {
        return;
    };
    let Some(name) = editor.original.as_deref() else {
        return;
    };
    if !editor.confirm_delete {
        editor.confirm_delete = true;
        cx.notify();
        return;
    }
    ws.config.agent_delegation.remove_role(name);
    close(ws, window, cx);
    ws.persist_config_async(cx);
}

fn render_editor(editor: &RoleEditor, cx: &Context<'_, CresoWorkspace>) -> Div {
    let theme = cx.theme();
    let access = Switch::new("delegation-role-read-only")
        .small()
        .checked(editor.read_only)
        .accessibility_label(String::from(tr!("settings.roles.read_only_role")))
        .on_change(cx.listener(|ws, checked, _, cx| {
            if let Some(ActiveModal::Settings(settings)) = &mut ws.modal.active
                && let Some(editor) = &mut settings.role_editor
            {
                editor.read_only = *checked;
                cx.notify();
            }
        }));
    let actions = div()
        .flex()
        .items_center()
        .flex_wrap()
        .gap_2()
        .when(editor.original.is_some(), |row| {
            row.child(
                Button::new("delegation-role-remove")
                    .small()
                    .danger()
                    .label(if editor.confirm_delete {
                        tr!("settings.roles.remove_from_all_agents")
                    } else {
                        tr!("common.remove")
                    })
                    .on_click(cx.listener(|ws, _, window, cx| remove(ws, window, cx))),
            )
        })
        .child(div().flex_1())
        .child(
            Button::new("delegation-role-cancel")
                .small()
                .label(tr!("common.cancel"))
                .on_click(cx.listener(|ws, _, window, cx| close(ws, window, cx))),
        )
        .child(
            Button::new("delegation-role-save")
                .small()
                .primary()
                .label(tr!("settings.roles.save_role"))
                .on_click(cx.listener(|ws, _, window, cx| save(ws, window, cx))),
        );
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_md()
        .bg(theme.sidebar)
        .text_xs()
        .child(tr!("settings.roles.role_name"))
        .child(Input::new(&editor.name))
        .child(tr!("settings.roles.one_line_description_shown_to_agents"))
        .child(Input::new(&editor.description))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(access)
                .child(tr!("settings.roles.read_only")),
        )
        .children(
            editor
                .error
                .map(|error| div().text_color(theme.danger).child(error)),
        )
        .child(actions)
}
