//! Compare individual preferences with the same defaults used for a new config.
//! Keep accounts, project data, secrets and installation state out of this view.
use super::SettingsModalState;
use super::section::{PREFERENCES, settings_query_matches};
use crate::workspace::CresoWorkspace;
use creso_core::AppConfig;
use creso_kit::component::{
    ActiveTheme, Sizable,
    button::{Button, ButtonVariants},
};
use creso_kit::{Context, Div, ParentElement, Styled, div, prelude::FluentBuilder as _};

pub(super) fn filter_button(
    settings: &SettingsModalState,
    cx: &Context<'_, CresoWorkspace>,
) -> Button {
    Button::new("settings-modified")
        .label(tr!("settings.modified.modified"))
        .when(settings.show_modified, ButtonVariants::primary)
        .on_click(cx.listener(|ws, _, window, cx| {
            if let Some(state) = ws.modal.settings_mut() {
                state.show_modified = !state.show_modified;
                state.recording_shortcut = None;
                state.search_scope = None;
                if !state.show_modified {
                    let input = state.search_input.clone();
                    super::prepare_search(ws, &input, window, cx);
                }
                cx.notify();
            }
        }))
}

pub(super) fn render_modified_settings(
    ws: &CresoWorkspace,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let defaults = AppConfig::default();
    let mut rows = div().flex().flex_col().gap_2().child(
        div()
            .text_sm()
            .child(tr!("settings.modified.modified_preferences")),
    );
    let mut found = false;
    for pref in PREFERENCES {
        if !(pref.changed)(&ws.config, &defaults)
            || !settings_query_matches(query, &[pref.key, pref.title.text(), pref.title.english()])
        {
            continue;
        }
        found = true;
        let info = tr!(
            "settings.modified.default",
            key = pref.key,
            config = (pref.describe)(&ws.config),
            defaults = (pref.describe)(&defaults)
        );
        rows = rows.child(
            ws.render_setting_row(
                pref.title.text(),
                info,
                Button::new(pref.key)
                    .small()
                    .label(tr!("common.reset"))
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        let mut next = ws.config.clone();
                        (pref.reset)(&mut next, AppConfig::default());
                        ws.apply_config_live(next, window, cx);
                        ws.apply_window_ui_scale(window, cx);
                        cx.notify();
                    })),
                cx,
            ),
        );
    }
    rows.when(!found, |rows| {
        rows.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(tr!("settings.modified.no_matching_modified_preferences")),
        )
    })
}
