//! Settings → Extensions: the settings enabled extensions declare (`[[settings]]`) and the MCP
//! servers they offer to agent chats (`[[mcp_servers]]`). Its own entity, created when the page
//! opens, so nothing here runs while the page is closed.

mod mcp;
mod model;
mod view;

use std::collections::{BTreeSet, HashMap};

use creso_core::config::ExtensionSettings;
use creso_extensions::addons::settings::{
    SecretStore, SettingContribution, SettingType, valid_secret,
};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext as _, Context, Entity, Subscription, WeakEntity, Window};
use serde_json::Value;

pub(crate) use self::model::Scope;
use crate::workspace::CresoWorkspace;

/// One extension with settings, as listed on the page.
#[derive(Debug, Clone)]
pub(crate) struct ExtensionEntry {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) schema: Vec<SettingContribution>,
    pub(crate) mcp_servers: Vec<creso_extensions::addons::mcp_servers::McpServerContribution>,
}

/// Identifies one text field.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct FieldKey {
    extension: String,
    setting: String,
    scope: Scope,
}

/// A text field and what is wrong with its content.
struct Field {
    input: Entity<InputState>,
    error: Option<String>,
}

/// The editor shown on the Settings → Extensions page.
pub(crate) struct ExtensionSettingsEditor {
    workspace: WeakEntity<CresoWorkspace>,
    extensions: Vec<ExtensionEntry>,
    /// The open project's folder, for overrides.
    root: Option<String>,
    /// Copy of the config's values, kept in step with every edit made here.
    stored: ExtensionSettings,
    /// Setting ids with a stored secret, per extension; `None` while they are read.
    secrets: Option<HashMap<String, BTreeSet<String>>>,
    fields: HashMap<FieldKey, Field>,
    subscriptions: Vec<Subscription>,
}

impl ExtensionSettingsEditor {
    pub(crate) fn new(
        workspace: WeakEntity<CresoWorkspace>,
        extensions: Vec<ExtensionEntry>,
        root: Option<String>,
        stored: ExtensionSettings,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let mut editor = Self {
            workspace,
            extensions,
            root,
            stored,
            secrets: None,
            fields: HashMap::new(),
            subscriptions: Vec::new(),
        };
        editor.create_fields(window, cx);
        editor.load_secrets(cx);
        editor
    }

    fn create_fields(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let mut keys = Vec::new();
        for entry in &self.extensions {
            for setting in &entry.schema {
                let key = |scope| FieldKey {
                    extension: entry.id.clone(),
                    setting: setting.id.clone(),
                    scope,
                };
                match setting.kind {
                    SettingType::String | SettingType::Number => {
                        keys.push((key(Scope::Global), false));
                        if setting.scope
                            == creso_extensions::addons::settings::SettingScope::Project
                            && self.root.is_some()
                        {
                            keys.push((key(Scope::Project), false));
                        }
                    }
                    SettingType::Secret => keys.push((key(Scope::Global), true)),
                    SettingType::Boolean | SettingType::Choice => {}
                }
            }
        }
        for (key, masked) in keys {
            let text = if masked {
                String::new()
            } else {
                self.stored_value(&key).map_or_default(model::display)
            };
            let placeholder = self.placeholder(&key);
            let input = cx.new(|cx| {
                let mut state = InputState::new(window, cx)
                    .placeholder(placeholder)
                    .masked(masked);
                state.set_value(text, window, cx);
                state
            });
            let subscribed_key = key.clone();
            self.subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |editor, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } if masked => {
                        editor.set_secret(&subscribed_key, window, cx);
                    }
                    InputEvent::PressEnter { .. } | InputEvent::Blur if !masked => {
                        editor.commit(&subscribed_key, cx);
                    }
                    _ => {}
                },
            ));
            self.fields.insert(key, Field { input, error: None });
        }
    }

    /// Reads which secrets are stored, without their values.
    fn load_secrets(&mut self, cx: &Context<'_, Self>) {
        let with_secrets: Vec<String> = self
            .extensions
            .iter()
            .filter(|entry| {
                entry
                    .schema
                    .iter()
                    .any(|setting| setting.kind == SettingType::Secret)
            })
            .map(|entry| entry.id.clone())
            .collect();
        if with_secrets.is_empty() {
            self.secrets = Some(HashMap::new());
            return;
        }
        cx.spawn(async move |this, cx| {
            let stored = cx
                .background_executor()
                .spawn(async move {
                    let store = SecretStore::for_user();
                    with_secrets
                        .into_iter()
                        .map(|id| {
                            let ids = store
                                .as_ref()
                                .and_then(|store| {
                                    store
                                        .stored(&id)
                                        .inspect_err(|err| {
                                            tracing::warn!(%id, %err, "Could not read which secrets are set");
                                        })
                                        .ok()
                                })
                                .unwrap_or_default();
                            (id, ids)
                        })
                        .collect::<HashMap<_, _>>()
                })
                .await;
            let _ = this.update(cx, |editor, cx| {
                editor.secrets = Some(stored);
                cx.notify();
            });
        })
        .detach();
    }

    fn setting(&self, extension: &str, setting: &str) -> Option<&SettingContribution> {
        self.extensions
            .iter()
            .find(|entry| entry.id == extension)?
            .schema
            .iter()
            .find(|item| item.id == setting)
    }

    /// The value stored for `key` itself, if it fits the setting.
    fn stored_value(&self, key: &FieldKey) -> Option<&Value> {
        let values = match key.scope {
            Scope::Global => self.stored.global(&key.extension),
            Scope::Project => self
                .root
                .as_deref()
                .and_then(|root| self.stored.project(root, &key.extension)),
        }?;
        let value = values.get(&key.setting)?;
        self.setting(&key.extension, &key.setting)
            .filter(|setting| setting.accepts(value))
            .map(|_| value)
    }

    /// What applies when `key` has no value: the default (global) or the global value (project).
    fn inherited(&self, key: &FieldKey) -> Option<&Value> {
        let setting = self.setting(&key.extension, &key.setting)?;
        match key.scope {
            Scope::Global => setting.default.as_ref(),
            Scope::Project => setting.effective(self.stored.global(&key.extension), None),
        }
    }

    fn placeholder(&self, key: &FieldKey) -> String {
        match self.setting(&key.extension, &key.setting) {
            Some(setting) if setting.kind == SettingType::Secret => {
                tr!("extensions.extension_settings.enter_a_new_value").into()
            }
            Some(setting) => model::placeholder(setting, self.inherited(key), key.scope),
            None => String::new(),
        }
    }

    fn commit(&mut self, key: &FieldKey, cx: &mut Context<'_, Self>) {
        let (Some(setting), Some(field)) = (
            self.setting(&key.extension, &key.setting),
            self.fields.get(key),
        ) else {
            return;
        };
        let text = field.input.read(cx).value().to_string();
        match model::parse_input(setting, &text) {
            Ok(value) => {
                if let Some(field) = self.fields.get_mut(key) {
                    field.error = None;
                }
                self.store(key, value, cx);
            }
            Err(error) => {
                if let Some(field) = self.fields.get_mut(key) {
                    field.error = Some(error);
                }
            }
        }
        cx.notify();
    }

    /// Stores (`Some`) or resets (`None`) a value in the config. Reads the workspace's current
    /// values and project, so edits from another window or a project switch are not overwritten.
    fn store(&mut self, key: &FieldKey, value: Option<Value>, cx: &mut Context<'_, Self>) {
        let key = key.clone();
        let updated = self.workspace.update(cx, |ws, cx| {
            let root = crate::workspace::extension_settings_root(ws);
            let stored = &mut ws.config.extension_settings;
            let (current, project) = match key.scope {
                Scope::Global => (stored.global(&key.extension), None),
                Scope::Project => {
                    let root = root.clone()?;
                    (stored.project(&root, &key.extension), Some(root))
                }
            };
            // Compare the raw value, so a value that no longer fits can still be reset.
            if current.and_then(|values| values.get(&key.setting)) != value.as_ref() {
                match &project {
                    Some(root) => stored.set_project(root, &key.extension, &key.setting, value),
                    None => stored.set_global(&key.extension, &key.setting, value),
                }
                ws.persist_config_async(cx);
            }
            Some((ws.config.extension_settings.clone(), root))
        });
        if let Ok(Some((stored, root))) = updated {
            self.stored = stored;
            self.root = root;
        }
        cx.notify();
    }

    fn set_secret(&mut self, key: &FieldKey, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(field) = self.fields.get_mut(key) else {
            return;
        };
        let value = field.input.read(cx).value().trim().to_owned();
        if !valid_secret(&value) {
            field.error =
                Some(tr!("extensions.extension_settings.enter_a_single_line_of_at").into());
            cx.notify();
            return;
        }
        field.error = None;
        field
            .input
            .update(cx, |input, cx| input.set_value("", window, cx));
        Self::change_secret(key.clone(), Some(value), cx);
    }

    /// Stores or deletes a secret off the UI thread, then tells running sessions.
    fn change_secret(key: FieldKey, value: Option<String>, cx: &Context<'_, Self>) {
        cx.spawn(async move |this, cx| {
            let (extension, setting) = (key.extension.clone(), key.setting.clone());
            let set = value.is_some();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let store = SecretStore::for_user()
                        .ok_or_else(|| std::io::Error::other("no configuration folder"))?;
                    value.map_or_else(
                        || store.clear(&extension, &setting),
                        |value| store.store(&extension, &setting, &value),
                    )
                })
                .await;
            let _ = this.update(cx, |editor, cx| {
                match result {
                    Ok(()) => {
                        let ids = editor
                            .secrets
                            .get_or_insert_default()
                            .entry(key.extension.clone())
                            .or_default();
                        if set {
                            ids.insert(key.setting.clone());
                        } else {
                            ids.remove(&key.setting);
                        }
                        let extension = key.extension.clone();
                        let _ = editor.workspace.update(cx, |ws, cx| {
                            crate::workspace::push_extension_settings(ws, &extension, cx);
                        });
                    }
                    Err(error) => {
                        tracing::warn!(%error, "could not change an extension secret");
                        if let Some(field) = editor.fields.get_mut(&key) {
                            field.error = Some(
                                tr!("extensions.extension_settings.the_secret_could_not_be_saved")
                                    .into(),
                            );
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// Creates the editor when Settings → Extensions opens.
pub(crate) fn open_settings_page(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let opened = matches!(
        &ws.modal.active,
        Some(crate::modals::ActiveModal::Settings(settings)) if settings.extensions.is_some()
    );
    if opened {
        return;
    }
    let entries = crate::workspace::extension_settings_entries(ws);
    let root = crate::workspace::extension_settings_root(ws);
    let stored = ws.config.extension_settings.clone();
    let workspace = cx.weak_entity();
    let editor =
        cx.new(|cx| ExtensionSettingsEditor::new(workspace, entries, root, stored, window, cx));
    if let Some(crate::modals::ActiveModal::Settings(settings)) = &mut ws.modal.active {
        settings.extensions = Some(editor);
    }
}
