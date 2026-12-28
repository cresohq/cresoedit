//! Settings → Environments editor: pick an environment, edit its name, color, targets and
//! variables, then save. Its own entity, created when the page opens, so nothing here runs while
//! the page is closed.

use std::path::PathBuf;

use creso_kit::component::input::{InputEvent, InputState};
use creso_kit::{AppContext as _, Context, Entity, Subscription, WeakEntity, Window};
use creso_projects::environments::{
    ENVIRONMENT_COLORS, EnvVar, Environment, LaunchTargets, parse_hex_color,
};

use super::registry;
use crate::workspace::CresoWorkspace;

/// One editable variable row.
pub(super) struct VarRow {
    pub(super) key: Entity<InputState>,
    pub(super) value: Entity<InputState>,
    pub(super) secret: bool,
}

/// Inputs for the selected environment.
pub(super) struct EnvironmentForm {
    pub(super) id: String,
    pub(super) name: Entity<InputState>,
    pub(super) color: Entity<InputState>,
    pub(super) targets: LaunchTargets,
    pub(super) rows: Vec<VarRow>,
    pub(super) error: Option<String>,
    subscriptions: Vec<Subscription>,
}

/// The editor entity shown on the Settings → Environments page.
pub(crate) struct EnvironmentEditor {
    workspace: WeakEntity<CresoWorkspace>,
    pub(super) root: Option<PathBuf>,
    pub(super) form: Option<EnvironmentForm>,
    /// Id of an environment whose Remove button was clicked once (click again to confirm).
    pub(super) confirm_remove: Option<String>,
}

impl EnvironmentEditor {
    pub(crate) fn new(
        workspace: WeakEntity<CresoWorkspace>,
        root: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let mut editor = Self {
            workspace,
            root,
            form: None,
            confirm_remove: None,
        };
        editor.select(None, window, cx);
        editor
    }

    /// The stored version of the environment being edited.
    pub(super) fn stored<'a>(&self, cx: &'a creso_kit::App) -> Option<&'a Environment> {
        let root = self.root.as_deref()?;
        let id = &self.form.as_ref()?.id;
        registry::project(cx, root)?.set.get(id)
    }

    /// Edits environment `id`, or the active (else first) environment with `None`.
    pub(crate) fn select(
        &mut self,
        id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.confirm_remove = None;
        let env = self
            .root
            .as_deref()
            .and_then(|root| registry::project(cx, root))
            .and_then(|project| {
                id.and_then(|id| project.set.get(id))
                    .or_else(|| project.set.active_environment())
                    .or_else(|| project.set.environments.first())
            })
            .cloned();
        self.form = env.map(|env| Self::build_form(&env, window, cx));
        cx.notify();
    }

    /// Saves unsaved edits; `false` (with the reason shown) when they do not validate.
    pub(super) fn save_if_dirty(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        if !self.is_dirty(cx) {
            return true;
        }
        self.save(window, cx);
        self.form.as_ref().is_none_or(|form| form.error.is_none())
    }

    /// Switches the form to `id` from the list, keeping unsaved edits by saving them first.
    pub(super) fn open_from_list(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.save_if_dirty(window, cx) {
            self.select(Some(id), window, cx);
        }
    }

    fn build_form(
        env: &Environment,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> EnvironmentForm {
        let mut subscriptions = Vec::new();
        let name = text_input(
            &env.name,
            tr!("environments.shared.name"),
            false,
            window,
            cx,
            &mut subscriptions,
        );
        let color = text_input(&env.color, "#RRGGBB", false, window, cx, &mut subscriptions);
        let rows = env
            .vars
            .iter()
            .map(|var| new_row(var, window, cx, &mut subscriptions))
            .collect();
        EnvironmentForm {
            id: env.id.clone(),
            name,
            color,
            targets: env.targets,
            rows,
            error: None,
            subscriptions,
        }
    }

    /// The environment as currently entered in the form.
    pub(super) fn draft(&self, cx: &creso_kit::App) -> Option<Environment> {
        let form = self.form.as_ref()?;
        Some(Environment {
            id: form.id.clone(),
            name: form.name.read(cx).value().to_string(),
            color: form.color.read(cx).value().trim().to_owned(),
            vars: form
                .rows
                .iter()
                .map(|row| EnvVar {
                    key: row.key.read(cx).value().to_string(),
                    value: row.value.read(cx).value().to_string(),
                    secret: row.secret,
                })
                // A row without a name and value is an unused new row.
                .filter(|var| !(var.key.trim().is_empty() && var.value.is_empty()))
                .collect(),
            targets: form.targets,
        })
    }

    /// `true` when the form differs from the stored environment.
    pub(super) fn is_dirty(&self, cx: &creso_kit::App) -> bool {
        match (self.draft(cx), self.stored(cx)) {
            (Some(draft), Some(stored)) => !same_content(&draft, stored),
            _ => false,
        }
    }

    pub(super) fn add_row(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(mut form) = self.form.take() else {
            return;
        };
        let row = new_row(&EnvVar::default(), window, cx, &mut form.subscriptions);
        row.key.update(cx, |input, cx| input.focus(window, cx));
        form.rows.push(row);
        self.form = Some(form);
        cx.notify();
    }

    pub(super) fn remove_row(&mut self, index: usize, cx: &mut Context<'_, Self>) {
        if let Some(form) = &mut self.form
            && index < form.rows.len()
        {
            form.rows.remove(index);
            cx.notify();
        }
    }

    pub(super) fn toggle_secret(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(row) = self.form.as_mut().and_then(|form| form.rows.get_mut(index)) else {
            return;
        };
        row.secret = !row.secret;
        let secret = row.secret;
        row.value
            .update(cx, |input, cx| input.set_masked(secret, window, cx));
        cx.notify();
    }

    pub(super) fn set_targets(&mut self, targets: LaunchTargets, cx: &mut Context<'_, Self>) {
        if let Some(form) = &mut self.form {
            form.targets = targets;
            cx.notify();
        }
    }

    pub(super) fn set_color(&self, hex: &str, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(form) = &self.form {
            form.color
                .update(cx, |input, cx| input.set_value(hex.to_owned(), window, cx));
            cx.notify();
        }
    }

    /// Activates `id` (or none) through the workspace, which asks first for Production.
    pub(super) fn request_switch(
        &self,
        id: Option<String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let _ = self.workspace.update(cx, |ws, cx| {
            super::bridge::request_switch(ws, root, id, window, cx);
        });
    }

    /// Asks for a `.env` file and imports it as a new environment.
    pub(super) fn import_dotenv(&self, window: &Window, cx: &mut Context<'_, Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let _ = self.workspace.update(cx, |_, cx| {
            super::bridge::import_dotenv(root, window, cx);
        });
    }

    /// Validates and saves the form.
    pub(super) fn save(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let (Some(root), Some(draft)) = (self.root.clone(), self.draft(cx)) else {
            return;
        };
        let id = draft.id.clone();
        match registry::modify(&root, cx, |set| set.update(draft)) {
            Ok(()) => self.select(Some(&id), window, cx),
            Err(err) => {
                if let Some(form) = &mut self.form {
                    form.error = Some(err);
                }
                cx.notify();
            }
        }
    }

    /// Runs a change on the project's environments, then edits `select(result)`.
    pub(super) fn change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
        change: impl FnOnce(
            &mut creso_projects::environments::EnvironmentSet,
        )
            -> Result<Option<String>, creso_projects::environments::EnvironmentError>,
    ) {
        let Some(root) = self.root.clone() else {
            return;
        };
        match registry::modify(&root, cx, change) {
            Ok(select) => self.select(select.as_deref(), window, cx),
            Err(err) => {
                if let Some(form) = &mut self.form {
                    form.error = Some(err);
                }
                cx.notify();
            }
        }
    }
}

/// Default color offered when the stored one cannot be parsed.
pub(super) fn swatch_color(hex: &str) -> [u8; 3] {
    parse_hex_color(hex)
        .or_else(|| {
            ENVIRONMENT_COLORS
                .first()
                .and_then(|(_, hex)| parse_hex_color(hex))
        })
        .unwrap_or([0x3B, 0x82, 0xF6])
}

/// Compares what the form edits, ignoring surrounding whitespace that saving trims.
fn same_content(draft: &Environment, stored: &Environment) -> bool {
    draft.name.trim() == stored.name
        && draft.color.eq_ignore_ascii_case(&stored.color)
        && draft.targets == stored.targets
        && draft.vars.len() == stored.vars.len()
        && draft
            .vars
            .iter()
            .zip(&stored.vars)
            .all(|(a, b)| a.key.trim() == b.key && a.value == b.value && a.secret == b.secret)
}

fn new_row(
    var: &EnvVar,
    window: &mut Window,
    cx: &mut Context<'_, EnvironmentEditor>,
    subscriptions: &mut Vec<Subscription>,
) -> VarRow {
    VarRow {
        key: text_input(&var.key, "NAME", false, window, cx, subscriptions),
        value: text_input(&var.value, "value", var.secret, window, cx, subscriptions),
        secret: var.secret,
    }
}

fn text_input(
    value: &str,
    placeholder: &'static str,
    masked: bool,
    window: &mut Window,
    cx: &mut Context<'_, EnvironmentEditor>,
    subscriptions: &mut Vec<Subscription>,
) -> Entity<InputState> {
    let value = value.to_owned();
    let input = cx.new(|cx| {
        let mut state = InputState::new(window, cx)
            .placeholder(placeholder)
            .masked(masked);
        state.set_value(value, window, cx);
        state
    });
    subscriptions.push(cx.subscribe_in(
        &input,
        window,
        |editor, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => editor.save(window, cx),
            InputEvent::Focus | InputEvent::Blur => {}
        },
    ));
    input
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_content_ignores_whitespace_that_saving_trims() {
        let stored = Environment {
            id: "env-1".into(),
            name: "Dev".into(),
            color: "#3B82F6".into(),
            vars: vec![EnvVar::new("A", "1")],
            targets: LaunchTargets::default(),
        };
        let mut draft = stored.clone();
        draft.name = " Dev ".into();
        draft.color = "#3b82f6".into();
        if let Some(var) = draft.vars.first_mut() {
            var.key = " A".into();
        }
        assert!(same_content(&draft, &stored));
        if let Some(var) = draft.vars.first_mut() {
            var.secret = true;
        }
        assert!(!same_content(&draft, &stored));
        assert_eq!(swatch_color("nope"), [0x3B, 0x82, 0xF6]);
    }
}
