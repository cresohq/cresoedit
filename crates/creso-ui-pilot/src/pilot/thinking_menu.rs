//! Thinking-level picker of the Pilot: on each provider entry in the settings and on each issue
//! in the queue. The levels are read from the cached CLI data when the menu opens.

use std::rc::Rc;

use creso_agents::ProviderId;
use creso_kit::component::Sizable;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use creso_kit::{App, Context, ElementId, IntoElement};
use creso_pilot::{PilotThinking, ThinkingChoice};

use super::{ModelCatalog, live_catalog_menu};

/// Called with the picked level (`None` = "Default").
pub(crate) type OnPick = Rc<dyn Fn(Option<PilotThinking>, &mut App)>;

/// Button label: `Default thinking` or `Thinking: High`.
pub(super) fn button_label(thinking: Option<&PilotThinking>) -> String {
    thinking.map_or_else(
        || String::from(tr!("pilot.thinking_menu.default_thinking")),
        |t| {
            tr!(
                "pilot.thinking_menu.thinking",
                value = capitalized(&t.value)
            )
        },
    )
}

fn capitalized(value: &str) -> String {
    let mut chars = value.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// Menu entries: "Default", the provider's levels, and a saved level the CLI did not report.
pub(super) fn menu_choices(
    known: Vec<ThinkingChoice>,
    current: Option<&PilotThinking>,
) -> Vec<Option<ThinkingChoice>> {
    let mut choices: Vec<Option<ThinkingChoice>> = vec![None];
    let saved_missing = current.filter(|saved| !known.iter().any(|c| &c.thinking == *saved));
    choices.extend(known.into_iter().map(Some));
    if let Some(saved) = saved_missing {
        choices.push(Some(ThinkingChoice {
            thinking: saved.clone(),
            label: capitalized(&saved.value),
        }));
    }
    choices
}

/// Thinking picker for runs of `provider` with `model` (`None` = default model): an outlined
/// button with `outline`, else a ghost button.
pub(crate) fn thinking_button(
    id: impl Into<ElementId>,
    provider: Option<ProviderId>,
    model: Option<String>,
    current: Option<PilotThinking>,
    tooltip: &'static str,
    outline: bool,
    on_pick: OnPick,
) -> impl IntoElement {
    let button = Button::new(id).xsmall();
    let button = if outline {
        button.outline()
    } else {
        button.ghost()
    };
    let label = format!("{} ▾", button_label(current.as_ref()));
    let fill = Rc::new(
        move |mut menu: PopupMenu, cx: &mut Context<'_, PopupMenu>| {
            let known = provider.map_or_else(Vec::new, |provider| {
                ModelCatalog::thinking_menu(provider, model.as_deref(), cx)
            });
            let only_default = known.is_empty();
            for choice in menu_choices(known, current.as_ref()) {
                let thinking = choice.as_ref().map(|c| c.thinking.clone());
                let text = choice.map_or_else(
                    || String::from(tr!("pilot.thinking_menu.default")),
                    |c| c.label,
                );
                let checked = thinking == current;
                let on_pick = on_pick.clone();
                menu = menu.item(
                    PopupMenuItem::new(text)
                        .checked(checked)
                        .on_click(move |_, _, cx| on_pick(thinking.clone(), cx)),
                );
            }
            if only_default {
                let note = match provider {
                    Some(p) if ModelCatalog::is_loading(p, cx) => {
                        String::from(tr!("pilot.thinking_menu.loading_thinking_levels"))
                    }
                    Some(p) => tr!(
                        "pilot.thinking_menu.reported_no_thinking_levels_yet",
                        p = p.display_name()
                    ),
                    None => String::from(tr!("pilot.thinking_menu.add_a_provider_first")),
                };
                menu = menu.item(PopupMenuItem::new(note).disabled(true));
            }
            menu
        },
    );
    button
        .label(label)
        .tooltip(tooltip)
        .dropdown_menu(move |menu, window, cx| live_catalog_menu(menu, provider, window, cx, &fill))
}

#[cfg(test)]
mod tests {
    use creso_pilot::{PilotThinking, ThinkingChoice};

    use super::{button_label, menu_choices};

    fn level(value: &str) -> PilotThinking {
        PilotThinking {
            option: String::from("effort"),
            value: value.to_owned(),
        }
    }

    #[test]
    fn labels_name_the_level() {
        assert_eq!(button_label(None), "Default thinking");
        assert_eq!(button_label(Some(&level("high"))), "Thinking: High");
        assert_eq!(button_label(Some(&level(""))), "Thinking: ");
    }

    #[test]
    fn saved_levels_stay_selectable() {
        let known = vec![ThinkingChoice {
            thinking: level("low"),
            label: String::from("Low"),
        }];
        let choices = menu_choices(known.clone(), Some(&level("max")));
        let labels: Vec<_> = choices
            .iter()
            .map(|c| c.as_ref().map(|c| c.label.as_str()))
            .collect();
        assert_eq!(labels, [None, Some("Low"), Some("Max")]);
        assert_eq!(menu_choices(known, Some(&level("low"))).len(), 2);
    }
}
