//! Settings → Extensions and Settings → Languages.
//!
//! [`ExtensionPages`] is what the two pages show: it lives in the open Settings window, so closed
//! Settings hold and compute nothing of it. What is installed or offered stays in [`Addons`].

mod list;
mod rows;

use creso_kit::component::ActiveTheme;
use creso_kit::component::input::{InputEvent, InputState};
use creso_kit::{
    App, AppContext as _, Context, Div, Entity, ParentElement, Styled, Subscription, Window, div,
};
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;

pub(crate) use super::details::render as render_details;
pub(crate) use super::languages::render as render_languages;
pub(crate) use super::update_ui::update_count;
pub(crate) use list::render as render_extensions;
pub(super) use list::{RowLook, all_rows, icon, row_controls, row_look};
pub(super) use rows::{Listing, Row, listing};

use super::{Addons, CresoWorkspace};
use crate::extension_settings::ExtensionSettingsEditor;
use crate::settings_modal::SettingsCategory;

/// State of both pages while Settings is open.
#[derive(Default)]
pub(crate) struct ExtensionPages {
    /// Discover instead of Installed.
    discover: bool,
    /// The extension whose details take the place of the list.
    details: Option<String>,
    /// The settings that extension declares.
    pub(super) editor: Option<Entity<ExtensionSettingsEditor>>,
    search: Option<SearchField>,
    language_search: Option<SearchField>,
}

struct SearchField {
    input: Entity<InputState>,
    _changed: Subscription,
}

impl SearchField {
    fn new(
        placeholder: fn() -> &'static str,
        window: &mut Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).localized_placeholder(placeholder, window, cx));
        let changed = cx.subscribe(&input, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            input,
            _changed: changed,
        }
    }
}

impl ExtensionPages {
    pub(super) fn details(&self) -> Option<&str> {
        self.details.as_deref()
    }

    pub(super) fn language_search(&self) -> Option<&Entity<InputState>> {
        self.language_search.as_ref().map(|search| &search.input)
    }
}

/// What a search field holds, in lower case.
pub(super) fn search_text(input: Option<&Entity<InputState>>, cx: &App) -> String {
    input.map_or_default(|input| input.read(cx).value().trim().to_lowercase())
}

fn pages_mut(ws: &mut CresoWorkspace) -> Option<&mut ExtensionPages> {
    ws.modal
        .settings_mut()
        .map(|settings| &mut settings.extensions)
}

/// Prepares Settings → Extensions when it opens: the list, without a search.
pub(crate) fn open_extensions(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let search = SearchField::new(
        || tr!("extensions.extensions.search_extensions"),
        window,
        cx,
    );
    if let Some(pages) = pages_mut(ws) {
        pages.search = Some(search);
        pages.details = None;
        pages.editor = None;
    }
    ws.refresh_addon_catalog_if_needed(window, cx);
}

/// Prepares Settings → Languages when it opens.
pub(crate) fn open_languages(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let search = SearchField::new(|| tr!("extensions.languages.search_languages"), window, cx);
    if let Some(pages) = pages_mut(ws) {
        pages.language_search = Some(search);
    }
    ws.refresh_addon_catalog_if_needed(window, cx);
}

/// Keeps a test from asking for the online catalog.
#[cfg(test)]
pub(crate) const fn work_offline(ws: &mut CresoWorkspace) {
    ws.extensions.addons.checked_catalog = true;
}

/// Opens Settings → Extensions with `filter` in its search field.
pub(crate) fn show_extensions(
    ws: &mut CresoWorkspace,
    filter: &str,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    show(ws, SettingsCategory::Extensions, window, cx);
    let input = pages_mut(ws).and_then(|pages| Some(pages.search.as_ref()?.input.clone()));
    if let Some(input) = input {
        input.update(cx, |input, cx| {
            input.set_value(filter.to_owned(), window, cx);
        });
    }
}

/// Opens Settings → Languages with `filter` in its search field.
pub(crate) fn show_language(
    ws: &mut CresoWorkspace,
    filter: &str,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    show(ws, SettingsCategory::Languages, window, cx);
    let input = pages_mut(ws).and_then(|pages| pages.language_search().cloned());
    if let Some(input) = input {
        input.update(cx, |input, cx| {
            input.set_value(filter.to_owned(), window, cx);
        });
    }
}

fn show(
    ws: &mut CresoWorkspace,
    page: SettingsCategory,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if ws.modal.settings().is_none() {
        ws.dismiss_modal(window, cx);
    }
    ws.open_settings_at(page, window, cx);
}

/// Shows the details of the extension `id` in place of the list.
pub(super) fn open_details(
    ws: &mut CresoWorkspace,
    id: String,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    // A result of the search across all settings leads to the page itself.
    let searching = ws
        .modal
        .settings()
        .is_some_and(|settings| !settings.search_input.read(cx).value().trim().is_empty());
    if searching {
        ws.set_settings_category(SettingsCategory::Extensions, window, cx);
    }
    if let Some(pages) = pages_mut(ws) {
        pages.details = Some(id);
        pages.editor = None;
    }
    sync_details(ws, window, cx);
    cx.notify();
}

pub(super) fn close_details(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    if let Some(pages) = pages_mut(ws) {
        pages.details = None;
        pages.editor = None;
    }
    cx.notify();
}

/// Gives the open details the settings their extension declares now: after it was installed,
/// updated, or turned on or off. An editor that still fits stays, with what is typed in it.
pub(super) fn sync_details(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(id) = pages_mut(ws).and_then(|pages| pages.details.clone()) else {
        return;
    };
    if ws.extensions.addons.inventory_loaded() && all_rows(ws).find(&id).is_none() {
        // Removed, and not in the catalog.
        close_details(ws, cx);
        return;
    }
    let entry = crate::workspace::extension_settings_entries(ws)
        .into_iter()
        .find(|entry| entry.id == id);
    let current = pages_mut(ws).and_then(|pages| pages.editor.clone());
    let fits = match (&entry, &current) {
        (Some(entry), Some(editor)) => editor.read(cx).shows(entry),
        (None, None) => true,
        _ => false,
    };
    if fits {
        return;
    }
    let editor = entry.map(|entry| crate::extension_settings::editor(ws, entry, window, cx));
    if let Some(pages) = pages_mut(ws) {
        pages.editor = editor;
    }
}

/// A heading above a group of rows.
pub(super) fn heading(text: &'static str, cx: &App) -> Div {
    div()
        .text_xs()
        .font_weight(creso_kit::FontWeight::SEMIBOLD)
        .text_color(cx.theme().muted_foreground)
        .child(text)
}
