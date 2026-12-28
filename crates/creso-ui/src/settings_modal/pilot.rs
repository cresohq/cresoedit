//! Settings → Creso Pilot: the current project's Pilot settings.

use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::{ActiveTheme, Sizable};
use creso_kit::{Context, Div, div};

use super::SettingsModalState;
use super::section::{SettingsSection, settings_page};
use crate::pilot::PilotSettingsPage;
use crate::workspace::CresoWorkspace;

/// Words that find the whole page (each row also has its own).
const KEYWORDS: &[&str] = &["creso pilot", "pilot settings"];

/// Settings → Creso Pilot page (a free function so `CresoWorkspace` gains no `impl` file).
pub(super) fn render_settings_pilot(
    ws: &CresoWorkspace,
    settings: &SettingsModalState,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let muted = cx.theme().muted_foreground;
    let mut section = SettingsSection::new("Creso Pilot", query, KEYWORDS);
    if crate::environments::active_root(ws).is_none() {
        section.row(
            tr_key!("settings.pilot.pilot_settings"),
            KEYWORDS,
            |label| {
                ws.render_setting_row(
                    label,
                    tr!("settings.pilot.open_a_project_folder_to_set"),
                    div(),
                    cx,
                )
            },
        );
        return settings_page([section.finish(muted)]);
    }
    match &settings.pilot {
        Some(editor) if section.query().is_empty() && query.is_empty() => {
            section.child(editor.clone());
        }
        _ => {
            for page in PilotSettingsPage::ALL {
                section.row(page.search_label(), page.keywords(), |label| {
                    ws.render_setting_row(
                        label,
                        page.summary(),
                        Button::new(("settings-pilot-page", page as usize))
                            .small()
                            .primary()
                            .label(tr!("settings.pilot.open"))
                            .on_click(cx.listener(move |ws, _, window, cx| {
                                crate::pilot::open_settings(ws, Some(page), window, cx);
                            })),
                        cx,
                    )
                });
            }
        }
    }
    settings_page([section.finish(muted)])
}

#[cfg(test)]
mod tests {
    use super::super::section::settings_query_matches;
    use crate::pilot::PilotSettingsPage;

    /// The rows a search for `query` shows (label or keywords match, like `SettingsSection`).
    fn found(query: &str) -> Vec<PilotSettingsPage> {
        PilotSettingsPage::ALL
            .into_iter()
            .filter(|page| {
                settings_query_matches(query, &[page.search_label()])
                    || settings_query_matches(query, page.keywords())
            })
            .collect()
    }

    #[test]
    fn search_finds_the_page_of_a_setting() {
        for query in [
            "pickup label",
            "parallel issues",
            "retry interval",
            "base branch",
            "checks one at a time",
        ] {
            assert_eq!(found(query), [PilotSettingsPage::Issues], "{query}");
        }
        assert_eq!(found("priority"), [PilotSettingsPage::Providers]);
        assert_eq!(found("template"), [PilotSettingsPage::Environment]);
        assert_eq!(found("workflow"), [PilotSettingsPage::Workflow]);
        assert_eq!(found("revoke"), [PilotSettingsPage::Safety]);
        assert_eq!(found("pilot").len(), PilotSettingsPage::ALL.len());
        assert_eq!(found("minimap"), []);
    }
}
