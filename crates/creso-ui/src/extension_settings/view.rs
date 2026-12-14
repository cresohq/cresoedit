//! Rendering of the Settings → Extensions editor.

use creso_extensions::addons::settings::{SettingContribution, SettingScope, SettingType};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::{
    Context, Div, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, px, rems,
};
use serde_json::Value;

use super::model::{self, Scope};
use super::{ExtensionEntry, ExtensionSettingsEditor, FieldKey};

impl Render for ExtensionSettingsEditor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        if self.extensions.is_empty() {
            return div()
                .text_xs()
                .text_color(muted)
                .child("No enabled extension declares settings or MCP servers.");
        }
        let mut page = div().flex().flex_col().gap_4();
        for entry in &self.extensions {
            page = page.child(self.render_extension(entry, cx));
        }
        page
    }
}

impl ExtensionSettingsEditor {
    fn render_extension(&self, entry: &ExtensionEntry, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let mut rows = div().flex().flex_col().gap_2().child(
            div()
                .text_sm()
                .text_color(theme.foreground)
                .child(entry.name.clone()),
        );
        for setting in &entry.schema {
            rows = rows.child(self.render_setting(entry, setting, cx));
        }
        for server in &entry.mcp_servers {
            rows = rows.child(self.render_mcp_server(entry, server, cx));
        }
        rows
    }

    fn render_setting(
        &self,
        entry: &ExtensionEntry,
        setting: &SettingContribution,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let key = |scope| FieldKey {
            extension: entry.id.clone(),
            setting: setting.id.clone(),
            scope,
        };
        let global = key(Scope::Global);
        let mut description = setting.description.clone().unwrap_or_default();
        if setting.kind == SettingType::Number
            && let Some(limits) = model::limits(setting)
        {
            description = join(&description, &format!("A number {limits}"));
        }
        let mut card = div()
            .flex()
            .flex_col()
            .gap_1()
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .bg(theme.sidebar)
            .child(row(
                setting.title.clone(),
                description,
                self.render_control(setting, &global, cx),
                cx,
            ));
        card = card.children(self.error(&global, cx));
        if setting.scope == SettingScope::Project {
            card = card.child(self.render_project(setting, &key(Scope::Project), cx));
        }
        card
    }

    fn render_project(
        &self,
        setting: &SettingContribution,
        key: &FieldKey,
        cx: &Context<'_, Self>,
    ) -> Div {
        let muted = cx.theme().muted_foreground;
        if self.root.is_none() {
            return div()
                .text_xs()
                .text_color(muted)
                .child("Open a project folder to override this setting there.");
        }
        let control = self.render_control(setting, key, cx);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(row(
                "This project".into(),
                "Overrides the global value in the open project".into(),
                control,
                cx,
            ))
            .children(self.error(key, cx))
    }

    fn error(&self, key: &FieldKey, cx: &Context<'_, Self>) -> Option<Div> {
        let error = self.fields.get(key)?.error.clone()?;
        Some(div().text_xs().text_color(cx.theme().danger).child(error))
    }

    fn render_control(
        &self,
        setting: &SettingContribution,
        key: &FieldKey,
        cx: &Context<'_, Self>,
    ) -> Div {
        let mut control = div().flex().flex_row().items_center().gap_1();
        let id = format!(
            "ext-setting-{}-{}-{:?}",
            key.extension, key.setting, key.scope
        );
        match setting.kind {
            SettingType::String | SettingType::Number => {
                if let Some(field) = self.fields.get(key) {
                    control =
                        control.child(div().w(rems(14.0)).child(Input::new(&field.input).small()));
                }
            }
            SettingType::Boolean => {
                let options = [(Value::Bool(true), "On"), (Value::Bool(false), "Off")];
                control = self.choices(control, &id, key, setting, &options, cx);
            }
            SettingType::Choice => {
                let options: Vec<(Value, &str)> = setting
                    .options
                    .iter()
                    .map(|option| (Value::String(option.clone()), option.as_str()))
                    .collect();
                control = self.choices(control, &id, key, setting, &options, cx);
            }
            SettingType::Secret => control = self.render_secret(control, &id, key, cx),
        }
        control
    }

    /// Pills for the values; on a project row also **Use global**, on a global row **Reset**
    /// while a value is stored.
    fn choices(
        &self,
        mut control: Div,
        id: &str,
        key: &FieldKey,
        setting: &SettingContribution,
        options: &[(Value, &str)],
        cx: &Context<'_, Self>,
    ) -> Div {
        let stored = self.stored_value(key).cloned();
        let shown = match key.scope {
            Scope::Global => stored.clone().or_else(|| setting.default.clone()),
            Scope::Project => stored.clone(),
        };
        if key.scope == Scope::Project {
            let inherited = self.inherited(key).map(model::display);
            let label =
                inherited.map_or_else(|| "Use global".into(), |value| format!("Global ({value})"));
            control = control.child(Self::pill(
                format!("{id}-global"),
                label,
                stored.is_none(),
                key,
                None,
                cx,
            ));
        }
        for (index, (value, label)) in options.iter().enumerate() {
            let active = shown.as_ref() == Some(value);
            control = control.child(Self::pill(
                format!("{id}-{index}"),
                (*label).to_owned(),
                active,
                key,
                Some(value.clone()),
                cx,
            ));
        }
        if key.scope == Scope::Global && stored.is_some() {
            let reset = key.clone();
            control = control.child(
                Button::new(format!("{id}-reset"))
                    .xsmall()
                    .ghost()
                    .label("Reset")
                    .on_click(cx.listener(move |editor, _, _, cx| editor.store(&reset, None, cx))),
            );
        }
        control
    }

    fn pill(
        id: String,
        label: String,
        active: bool,
        key: &FieldKey,
        value: Option<Value>,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let (surface, text) = if active {
            (theme.primary, theme.primary_foreground)
        } else {
            (theme.secondary, theme.secondary_foreground)
        };
        let hover = if active {
            theme.primary
        } else {
            theme.secondary_hover
        };
        let key = key.clone();
        div()
            .id(id)
            .px_2p5()
            .py_1()
            .rounded_sm()
            .cursor_pointer()
            .text_xs()
            .bg(surface)
            .text_color(text)
            .hover(move |style| style.bg(hover))
            .child(label)
            .on_click(cx.listener(move |editor, _, _, cx| editor.store(&key, value.clone(), cx)))
    }

    fn render_secret(
        &self,
        mut control: Div,
        id: &str,
        key: &FieldKey,
        cx: &Context<'_, Self>,
    ) -> Div {
        let muted = cx.theme().muted_foreground;
        let stored = self.secrets.as_ref().map(|secrets| {
            secrets
                .get(&key.extension)
                .is_some_and(|ids| ids.contains(&key.setting))
        });
        let status = match stored {
            None => "Loading…",
            Some(true) => "Stored",
            Some(false) => "Not set",
        };
        control = control.child(
            div()
                .text_xs()
                .text_color(muted)
                .min_w(px(48.0))
                .child(status),
        );
        if let Some(field) = self.fields.get(key) {
            control = control.child(div().w(rems(11.0)).child(Input::new(&field.input).small()));
        }
        let set = key.clone();
        control = control.child(
            Button::new(format!("{id}-set"))
                .xsmall()
                .primary()
                .label("Set")
                .on_click(
                    cx.listener(move |editor, _, window, cx| editor.set_secret(&set, window, cx)),
                ),
        );
        if stored == Some(true) {
            let clear = key.clone();
            control = control.child(
                Button::new(format!("{id}-clear"))
                    .xsmall()
                    .ghost()
                    .label("Clear")
                    .on_click(cx.listener(move |_, _, _, cx| {
                        Self::change_secret(clear.clone(), None, cx);
                    })),
            );
        }
        control
    }
}

fn join(first: &str, second: &str) -> String {
    if first.is_empty() {
        second.to_owned()
    } else {
        format!("{first} · {second}")
    }
}

pub(super) fn row(
    title: String,
    description: String,
    control: impl IntoElement,
    cx: &Context<'_, ExtensionSettingsEditor>,
) -> Div {
    let theme = cx.theme();
    let mut text = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .gap_0p5()
        .child(div().text_xs().text_color(theme.foreground).child(title));
    if !description.is_empty() {
        text = text.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(description),
        );
    }
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(text)
        .child(control)
}
