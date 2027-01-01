//! The extension developer's tools: **Reload**, broken development
//! folders in the list, **Show Log**, and the **Install from URL…** field.

use std::path::{Path, PathBuf};

use creso_core::{Document, DocumentId, LanguageId};
use creso_extensions::logs;
use creso_kit::assets::IconName;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::input::Input;
use creso_kit::component::{ActiveTheme, Disableable, Sizable};
use creso_kit::{AnyElement, Context, Div, IntoElement, ParentElement, Styled, Window, div, px};

use super::super::panel::message;
use super::Change;
use super::filter::matches;
use super::pages::{RowLook, row_look};
use crate::workspace::CresoWorkspace;

/// Text of an extension's log tab.
pub(super) fn log_text(name: &str, entries: &[logs::LogEntry]) -> String {
    if entries.is_empty() {
        return tr!(
            "extensions.developer.has_not_written_anything_or_failed",
            name
        );
    }
    logs::format(entries)
}

/// Re-reads every manifest, development folders included, and restarts extension processes.
pub(super) fn reload(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.change_addons(window, cx, |_| Ok(()));
}

/// Forgets a development folder; its files stay.
pub(super) fn remove_folder(
    ws: &mut CresoWorkspace,
    folder: PathBuf,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.change_addons(window, cx, move |store| {
        store.remove_development_folder(&folder)
    });
}

/// Opens the recent log of extension `id` in a new tab.
pub(super) fn show_log(
    ws: &mut CresoWorkspace,
    id: &str,
    name: &str,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let text = log_text(name, &logs::entries(id));
    let doc = Document::new_scratch(
        DocumentId::new(0),
        tr!("extensions.developer.log", name),
        LanguageId::from_path(Path::new("extension.log")),
        &text,
    );
    ws.register_doc_in_focused_pane(doc, true, false, window, cx);
    cx.notify();
}

/// Rows for remembered development folders that could not be loaded.
pub(super) fn render_development_errors(
    ws: &CresoWorkspace,
    filter: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Vec<AnyElement> {
    let addons = &ws.extensions.addons;
    let busy = addons.change != Change::Idle;
    let errors = addons
        .inventory
        .as_ref()
        .map_or(&[][..], |inventory| &inventory.development_errors);
    errors
        .iter()
        .enumerate()
        .filter_map(|(index, broken)| {
            let label = creso_core::text::file_label(&broken.folder);
            let path = broken.folder.display().to_string();
            if !matches(filter, &[&label, &path]) {
                return None;
            }
            let folder = broken.folder.clone();
            let look = RowLook {
                icon: IconName::Puzzle,
                name: label,
                badge: Some(tr!("extensions.shared.development").to_owned()),
                line: path,
                line_color: cx.theme().muted_foreground,
            };
            let row = row_look(look, cx)
                .child(
                    Button::new(("addon-reload-broken", index))
                        .small()
                        .label(tr!("extensions.developer.reload"))
                        .disabled(busy)
                        .on_click(cx.listener(|ws, _, window, cx| {
                            reload(ws, window, cx);
                        })),
                )
                .child(
                    Button::new(("addon-remove-broken", index))
                        .small()
                        .ghost()
                        .label(tr!("common.remove"))
                        .disabled(busy)
                        .on_click(cx.listener(move |ws, _, window, cx| {
                            remove_folder(ws, folder.clone(), window, cx);
                        })),
                );
            Some(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(row)
                    // In full: it says what to fix.
                    .child(
                        message(&broken.error, cx)
                            .px_2p5()
                            .text_color(cx.theme().warning),
                    )
                    .into_any_element(),
            )
        })
        .collect()
}

/// The **Install from URL…** field, while it is open.
pub(super) fn render_url_field(
    ws: &CresoWorkspace,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let state = &ws.extensions.addons;
    if !state.url_open {
        return None;
    }
    Some(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(message(
                tr!("extensions.developer.paste_a_github_release_link_or"),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().flex_1().min_w(px(0.0)).child(Input::new(&state.url)))
                    .child(
                        Button::new("extensions-url-install")
                            .small()
                            .label(tr!("common.install"))
                            .disabled(state.preparing.is_some())
                            .on_click(cx.listener(|ws, _, window, cx| {
                                super::trust::install_from_url(ws, window, cx);
                            })),
                    )
                    .child(
                        Button::new("extensions-url-cancel")
                            .small()
                            .ghost()
                            .label(tr!("common.cancel"))
                            .on_click(cx.listener(|ws, _, _, cx| {
                                ws.extensions.addons.url_open = false;
                                cx.notify();
                            })),
                    ),
            ),
    )
}

/// Opens or closes the **Install from URL…** field.
pub(super) fn toggle_url_field(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let state = &mut ws.extensions.addons;
    state.url_open = !state.url_open;
    if state.url_open {
        state.url.update(cx, |input, cx| input.focus(window, cx));
    }
    cx.notify();
}

#[cfg(test)]
mod tests {

    use std::time::SystemTime;

    use creso_extensions::logs::{LogEntry, LogKind};

    use super::log_text;

    #[test]
    fn logs_explain_an_empty_log_and_list_entries() {
        assert!(log_text("Hello", &[]).starts_with("Hello has not written anything"));
        let entry = LogEntry {
            at: SystemTime::now(),
            kind: LogKind::Timeout,
            text: "The extension did not respond in time".into(),
        };
        let text = log_text("Hello", &[entry]);
        assert!(text.ends_with(" timeout: The extension did not respond in time\n"));
    }
}
