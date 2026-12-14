//! Settings → Editor → Extension language tools.

use super::section::SettingsSection;
use crate::language_tools::formatting::{FormatterOption, languages};
use crate::workspace::CresoWorkspace;
use creso_core::LanguageId;
use creso_core::formatter::choice::{BUILTIN, FormatterPick, pick_formatter};
use creso_core::formatter::formatter_tool;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{Context, IntoElement, ParentElement, Styled, div};

/// The switch for problems, hover text and quick fixes from extensions.
pub(super) fn add_rows(
    ws: &CresoWorkspace,
    text: &mut SettingsSection<'_>,
    cx: &Context<'_, CresoWorkspace>,
) {
    text.row(
            "Extension language tools",
            &[
                "extension",
                "language",
                "lint",
                "linter",
                "problems",
                "diagnostics",
                "spell",
                "quick fix",
                "hover",
                "completion",
                "format",
                "color",
            ],
            |label| {
                let enabled = ws.config.extension_language_tools;
                ws.render_setting_row(
                    label,
                    "Let installed extensions check open files and offer problems, hover text, quick fixes, completions, formatting, and color swatches",
                    CresoWorkspace::render_pill_choice(
                        "settings-extension-language-tools",
                        if enabled { "On" } else { "Off" },
                        enabled,
                        cx,
                        |this, _, cx| crate::language_tools::toggle_setting(this, cx),
                    ),
                    cx,
                )
            },
        );
    text.row(
        "Extension decorations",
        &[
            "extension",
            "decoration",
            "gutter",
            "icon",
            "highlight",
            "underline",
            "inline hint",
            "inlay",
            "coverage",
            "todo",
        ],
        |label| {
            let enabled = ws.config.extension_decorations;
            ws.render_setting_row(
                label,
                "Let extension language tools add gutter icons, highlights, underlines, and inline hints to the editor",
                CresoWorkspace::render_pill_choice(
                    "settings-extension-decorations",
                    if enabled { "On" } else { "Off" },
                    enabled,
                    cx,
                    |this, _, cx| crate::language_tools::decorations::toggle_setting(this, cx),
                ),
                cx,
            )
        },
    );
}

/// One choice per language that extension formatters handle: the built-in formatter or one of
/// the extensions. Hidden while no enabled extension formats anything.
pub(super) fn add_formatter_rows(
    ws: &CresoWorkspace,
    text: &mut SettingsSection<'_>,
    cx: &Context<'_, CresoWorkspace>,
) {
    let languages = languages(ws);
    if languages.is_empty() {
        return;
    }
    text.row(
        "Formatters",
        &[
            "formatter",
            "format document",
            "format on save",
            "extension",
        ],
        |label| {
            let rows = languages
                .into_values()
                .map(|(language, options)| formatter_choice(ws, language, &options, cx));
            ws.render_setting_row(
                label,
                "Which formatter Format Document and Format on save use for each language",
                v_flex().gap_1().children(rows),
                cx,
            )
        },
    );
}

fn formatter_choice(
    ws: &CresoWorkspace,
    language: LanguageId,
    options: &[FormatterOption],
    cx: &Context<'_, CresoWorkspace>,
) -> gpui_kit::AnyElement {
    let key = language.syntax_key();
    let builtin = formatter_tool(language);
    let ids: Vec<&str> = options.iter().map(|(id, _)| id.as_str()).collect();
    let picked = ws.config.formatters.get(key).map(String::as_str);
    let active = pick_formatter(builtin.is_some(), &ids, picked);
    let builtin_button = builtin.map(|tool| {
        choice_button(
            key,
            BUILTIN,
            tool.to_owned(),
            active == FormatterPick::Builtin,
            cx,
        )
    });
    let extension_buttons = options.iter().enumerate().map(|(index, (id, name))| {
        let selected = active == FormatterPick::Extension(index);
        choice_button(key, id, name.to_string(), selected, cx)
    });
    h_flex()
        .gap_1()
        .justify_end()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(language.display_name()),
        )
        .children(builtin_button)
        .children(extension_buttons)
        .into_any_element()
}

fn choice_button(
    language: &'static str,
    id: &str,
    label: String,
    selected: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> Button {
    let choice = id.to_owned();
    Button::new(gpui_kit::SharedString::from(format!(
        "settings-formatter-{language}-{id}"
    )))
    .small()
    .label(label)
    .selected(selected)
    .on_click(cx.listener(move |ws, _, _, cx| {
        ws.config
            .formatters
            .insert(language.to_owned(), choice.clone());
        ws.persist_config_async(cx);
        cx.notify();
    }))
}
