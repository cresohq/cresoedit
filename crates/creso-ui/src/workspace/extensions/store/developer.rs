//! The extension developer's tools: **Load Extension Folder…**, **Reload**, broken development
//! folders in the list, **Show Log**, and the **Install from URL…** field.

use std::path::{Path, PathBuf};

use creso_core::{Document, DocumentId, LanguageId};
use creso_extensions::addons::DevelopmentError;
use creso_extensions::logs;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::{Context, Div, ParentElement, PathPromptOptions, Styled, Window, div, px};

use super::super::panel::{extension_row, message};
use super::filter::matches_type;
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

/// Name shown for a development folder that could not be loaded.
pub(super) fn folder_label(folder: &Path) -> String {
    folder.file_name().map_or_else(
        || folder.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Asks for an unpacked extension folder and loads it as a development extension.
pub(in crate::workspace::extensions) fn load_extension_folder(
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(tr!("extensions.developer.load_extension_folder_runs_its_dev").into()),
    });
    cx.spawn_in(window, async move |this, cx| match receiver.await {
        Ok(Ok(Some(paths))) => {
            if let Some(folder) = paths.into_iter().next() {
                let _ = this.update_in(cx, |ws, window, cx| {
                    ws.change_addons(window, cx, move |store| {
                        store.add_development_folder(&folder).map(drop)
                    });
                });
            }
        }
        Ok(Err(error)) => {
            let _ = this.update(cx, |ws, cx| {
                ws.extensions.addons.local_error = Some(error.to_string());
                cx.notify();
            });
        }
        _ => {}
    })
    .detach();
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

/// The **Reload** button of a development extension.
pub(super) fn render_reload_button(
    id: &str,
    busy: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> Button {
    Button::new(format!("addon-reload-{id}"))
        .small()
        .label(tr!("extensions.developer.reload"))
        .tooltip(tr!(
            "extensions.developer.read_the_manifest_again_and_restart"
        ))
        .disabled(busy)
        .on_click(cx.listener(|ws, _, window, cx| {
            reload(ws, window, cx);
        }))
}

/// Rows for remembered development folders that could not be loaded.
pub(super) fn render_development_errors(
    errors: &[DevelopmentError],
    filter: &str,
    busy: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> Vec<Div> {
    errors
        .iter()
        .enumerate()
        .filter_map(|(index, broken)| {
            let label = folder_label(&broken.folder);
            let path = broken.folder.display().to_string();
            if !matches_type(filter, "extension", &[&label, &path]) {
                return None;
            }
            let folder = broken.folder.clone();
            let actions = div()
                .flex()
                .items_center()
                .gap_1()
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
            let details = div()
                .flex()
                .flex_col()
                .child(message(&broken.error, cx))
                .child(message(&path, cx));
            Some(extension_row(
                label,
                Some(tr!("extensions.shared.development")),
                details,
                actions,
                cx,
            ))
        })
        .collect()
}

/// The **Install from URL…** field, while it is open.
pub(in crate::workspace::extensions) fn render_url_field(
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
pub(in crate::workspace::extensions) fn toggle_url_field(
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
    use std::path::Path;
    use std::time::SystemTime;

    use creso_extensions::logs::{LogEntry, LogKind};

    use super::{folder_label, log_text};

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

    #[test]
    fn broken_folders_are_named_after_the_folder() {
        assert_eq!(
            folder_label(Path::new("/home/me/creso-hello")),
            "creso-hello"
        );
    }
}
