//! Offers the missing language pack of the open file in a corner toast.
//!
//! The toast follows the active tab: nothing is stored about it except which languages the user
//! closed it for, so it needs no hook in the many places that open or switch files.

use std::collections::{BTreeSet, HashMap};

use creso_core::Document;
use creso_core::language_addons::AddonSpec;
use creso_kit::{Context, IntoElement, StatefulInteractiveElement as _};

use super::CresoWorkspace;
use crate::language_addons::{AddonState, LanguageAddons};
use creso_ui_shared::toast_card::{action_button, close_button, toast_card};

/// Language packs this window does not offer again until the next start.
#[derive(Debug, Default)]
pub(crate) struct LanguagePrompts {
    hidden: BTreeSet<&'static str>,
}

impl LanguagePrompts {
    fn hide(&mut self, id: &'static str) {
        self.hidden.insert(id);
    }

    /// Offers every missing pack again when the setting goes from off to on, also when another
    /// window or `config.toml` changed it.
    pub(super) fn setting_changed(&mut self, was_on: bool, is_on: bool) {
        if is_on && !was_on {
            self.hidden.clear();
        }
    }

    /// Keeps quiet about packs that were just removed: the user knows they are missing.
    pub(super) fn hide_removed<T>(
        &mut self,
        previous: &HashMap<&'static str, T>,
        installed: &HashMap<&'static str, T>,
    ) {
        for id in previous.keys().filter(|id| !installed.contains_key(*id)) {
            self.hide(id);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PromptAction {
    DontAskAgain,
    Install,
}

/// What the toast says and offers.
#[derive(Debug, PartialEq, Eq)]
struct PromptModel {
    title: String,
    detail: String,
    actions: Vec<(&'static str, PromptAction)>,
}

/// The toast for the pack `name` in `state` while `file` is open. `None` when there is nothing to
/// offer: the pack is installed, on its way in or out, or not looked up yet.
fn prompt_model(name: &str, file: &str, state: &AddonState) -> Option<PromptModel> {
    match state {
        AddonState::Available => Some(PromptModel {
            title: tr!("workspace.language_prompt.install_the_language_pack", name),
            detail: tr!(
                "workspace.language_prompt.has_no_syntax_highlighting_without_it",
                file
            ),
            actions: vec![
                (
                    tr!("workspace.language_prompt.dont_ask_again"),
                    PromptAction::DontAskAgain,
                ),
                (tr!("common.install"), PromptAction::Install),
            ],
        }),
        AddonState::Installing => Some(PromptModel {
            title: tr!(
                "workspace.language_prompt.installing_the_language_pack",
                name
            ),
            detail: tr!("workspace.language_prompt.gets_its_colors_as_soon_as", file),
            actions: Vec::new(),
        }),
        AddonState::Failed(error) => Some(PromptModel {
            title: tr!(
                "workspace.language_prompt.the_language_pack_is_not_working",
                name
            ),
            detail: error.clone(),
            actions: vec![
                (
                    tr!("workspace.language_prompt.dont_ask_again"),
                    PromptAction::DontAskAgain,
                ),
                (
                    tr!("workspace.language_prompt.try_again"),
                    PromptAction::Install,
                ),
            ],
        }),
        AddonState::Loading
        | AddonState::Updating(_)
        | AddonState::Installed { .. }
        | AddonState::Removing(_) => None,
    }
}

/// The pack `doc` could use, unless the user turned the offer off.
fn offered_pack(
    ws: &CresoWorkspace,
    doc: &Document,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<&'static AddonSpec> {
    if doc.is_image() || doc.is_media() || doc.is_custom() {
        return None;
    }
    let spec = AddonSpec::for_language(doc.language()).or_else(|| {
        if doc.language_selected() || doc.language() != creso_core::LanguageId::PlainText {
            return None;
        }
        cx.global::<LanguageAddons>().suggested(doc.path()?)
    })?;
    let quiet = ws.installed_languages.contains_key(spec.id)
        || ws.modal.language_prompts.hidden.contains(spec.id)
        || ws.config.language_prompt_dismissed(spec.id);
    // Last, because it reads the text: files too large for highlighting gain nothing from a pack.
    (!quiet && doc.allows_syntax_highlighting()).then_some(spec)
}

fn run(
    ws: &mut CresoWorkspace,
    spec: &'static AddonSpec,
    action: PromptAction,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    match action {
        PromptAction::Install => LanguageAddons::install(spec, cx),
        PromptAction::DontAskAgain => {
            if ws.config.dismiss_language_prompt(spec.id) {
                ws.persist_config_async(cx);
            }
        }
    }
    cx.notify();
}

/// The toast for the active file, when its language pack is missing.
pub(super) fn render_toast(
    ws: &CresoWorkspace,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<impl IntoElement + use<>> {
    // The AI workspace and a diff take the editor's place, so the file is not on screen.
    let covered = ws.agent_fullscreen_open || ws.git.active_diff.is_some();
    if !ws.config.suggest_language_packs || covered {
        return None;
    }
    let doc = ws.tabs.document(ws.active_focused_doc_id()?)?;
    let spec = offered_pack(ws, doc, cx)?;
    let model = prompt_model(
        spec.name,
        &doc.display_name(),
        cx.global::<LanguageAddons>().status(spec.id),
    )?;
    let close =
        close_button("language-prompt-dismiss", cx).on_click(cx.listener(move |ws, _, _, cx| {
            cx.stop_propagation();
            ws.modal.language_prompts.hide(spec.id);
            cx.notify();
        }));
    let actions = model
        .actions
        .iter()
        .enumerate()
        .map(|(index, &(label, action))| {
            let primary = action == PromptAction::Install;
            action_button(("language-prompt-action", index), label, primary, cx).on_click(
                cx.listener(move |ws, _, _, cx| {
                    cx.stop_propagation();
                    run(ws, spec, action, cx);
                }),
            )
        })
        .collect();
    Some(toast_card(
        "language-prompt",
        model.title,
        model.detail,
        Some(close),
        actions,
        cx,
    ))
}

/// Settings → Editor → Languages: turns the offer on or off. Turning it on also asks again about
/// languages answered with "Don't ask again".
pub(crate) fn toggle_suggestions(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    let on = !ws.config.suggest_language_packs;
    ws.config.suggest_language_packs = on;
    ws.modal.language_prompts.setting_changed(!on, on);
    if on {
        ws.config.language_prompts_dismissed.clear();
    }
    ws.persist_config_async(cx);
    cx.notify();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_a_missing_pack_and_names_the_file() {
        let model = prompt_model("Fish", "config.fish", &AddonState::Available);
        assert_eq!(
            model,
            Some(PromptModel {
                title: "Install the Fish language pack?".into(),
                detail: "“config.fish” has no syntax highlighting without it.".into(),
                actions: vec![
                    ("Don't ask again", PromptAction::DontAskAgain),
                    ("Install", PromptAction::Install),
                ],
            })
        );
    }

    #[test]
    fn shows_progress_and_the_error_of_a_failed_install() {
        let installing = prompt_model("Fish", "config.fish", &AddonState::Installing);
        assert!(installing.is_some_and(|model| model.actions.is_empty()));

        let failed = prompt_model("Fish", "a.fish", &AddonState::Failed("offline".into()));
        assert!(failed.is_some_and(|model| {
            model.detail == "offline"
                && model
                    .actions
                    .iter()
                    .any(|(_, action)| *action == PromptAction::Install)
        }));
    }

    #[test]
    fn stays_quiet_while_loading_and_for_installed_packs() {
        for state in [
            AddonState::Loading,
            AddonState::Updating("1.0.0".into()),
            AddonState::Removing("1.0.0".into()),
            AddonState::Installed {
                version: "1.0.0".into(),
                operation_error: None,
            },
        ] {
            assert_eq!(prompt_model("Fish", "a.fish", &state), None, "{state:?}");
        }
    }

    #[test]
    fn closed_offers_come_back_when_the_setting_is_turned_on() {
        let mut prompts = LanguagePrompts::default();
        prompts.hide("fish");
        for (was_on, is_on, hidden) in [
            (true, true, true),
            (true, false, true),
            (false, false, true),
            (false, true, false),
        ] {
            prompts.setting_changed(was_on, is_on);
            assert_eq!(
                prompts.hidden.contains("fish"),
                hidden,
                "{was_on} -> {is_on}"
            );
        }
    }

    #[test]
    fn a_removed_pack_is_not_offered_right_away() {
        let mut prompts = LanguagePrompts::default();
        let previous = HashMap::from([("fish", "1.0.0".to_owned()), ("go", "1.0.0".to_owned())]);
        let installed = HashMap::from([("go", "1.0.1".to_owned()), ("rust", "1.0.0".to_owned())]);
        prompts.hide_removed(&previous, &installed);
        assert_eq!(prompts.hidden, BTreeSet::from(["fish"]));
    }
}
