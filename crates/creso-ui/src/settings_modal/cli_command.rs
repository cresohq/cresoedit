//! Settings → Application → Terminal Command: the row of the `cresocli` program.

use creso_kit::component::{ActiveTheme as _, Sizable as _, button::Button};
use creso_kit::{ClipboardItem, Context, Div, ParentElement as _, Styled as _, div, px};

use super::controls::button_group;
use super::section::{SettingsSection, settings_names_match, settings_query_matches};
use crate::cli_command::{Activity, CliCommand, install, path_hint, remove, status};
use crate::workspace::CresoWorkspace;

/// Search words of the section.
pub(super) const SECTION_KEYWORDS: &[&str] = &["cli", "shell", "path", "terminal", "command line"];
/// Search words of the row.
const KEYWORDS: &[&str] = &["cresocli", "install", "uninstall", "remove", "agent chat"];

/// Whether a settings search for `query` shows the row (then it has to know what is installed).
pub(super) fn row_visible(query: &str) -> bool {
    let query = query.trim().to_lowercase();
    settings_names_match(
        &query,
        &[
            tr_key!("settings.navigation.application"),
            tr_key!("settings.application.terminal_command"),
        ],
    ) || settings_names_match(&query, &[tr_key!("settings.cli_command.cresocli_command")])
        || settings_query_matches(&query, SECTION_KEYWORDS)
        || settings_query_matches(&query, KEYWORDS)
}

pub(super) fn add_row(
    ws: &CresoWorkspace,
    section: &mut SettingsSection<'_>,
    cx: &Context<'_, CresoWorkspace>,
) {
    section.row(
        tr_key!("settings.cli_command.cresocli_command"),
        KEYWORDS,
        |label| render_row(ws, label, cx),
    );
}

fn render_row(ws: &CresoWorkspace, label: &'static str, cx: &Context<'_, CresoWorkspace>) -> Div {
    let theme = cx.theme();
    let state = cx.try_global::<CliCommand>();
    let activity = state.map_or(Activity::Looking, |state| state.activity);
    let report = state.and_then(|state| state.report.as_ref());
    let status = match (activity, report) {
        (Activity::Installing, _) => tr!("settings.cli_command.downloading").to_owned(),
        (Activity::Removing, _) => tr!("settings.cli_command.removing").to_owned(),
        (Activity::AddingToPath, _) => tr!("settings.cli_command.adding_to_path").to_owned(),
        (_, Some(report)) => status(report),
        (_, None) => tr!("settings.cli_command.looking").to_owned(),
    };

    let mut actions = button_group().items_center();
    if matches!(activity, Activity::None | Activity::Looking) {
        // Also for one the user unpacked into the same folder.
        #[cfg(windows)]
        if report.is_some_and(|report| report.path_hint == Some(creso_update::PathHint::UserPath)) {
            actions = actions.child(CresoWorkspace::render_step_button(
                "settings-add-cresocli-to-path",
                tr!("settings.cli_command.add_to_path"),
                cx,
                |_, _, cx| crate::cli_command::add_to_path(cx),
            ));
        }
        match report.map(|report| report.cli.as_ref()) {
            Some(None) => {
                let unsure = state.is_some_and(|state| state.unsure);
                let label = if unsure {
                    tr!("settings.cli_command.install_anyway")
                } else {
                    tr!("common.install")
                };
                actions = actions.child(CresoWorkspace::render_step_button(
                    "settings-install-cresocli",
                    label,
                    cx,
                    move |_, _, cx| install(unsure, cx),
                ));
            }
            Some(Some(cli)) if cli.by_app => {
                actions = actions.child(CresoWorkspace::render_step_button(
                    "settings-remove-cresocli",
                    tr!("common.remove"),
                    cx,
                    |_, _, cx| remove(cx),
                ));
            }
            _ => {}
        }
    }

    let mut details = div()
        .flex()
        .flex_col()
        .gap_1p5()
        .px_2p5()
        .pb_2()
        .text_xs()
        .child(div().text_color(theme.foreground).child(status));
    if let Some(error) = state.and_then(|state| state.error.clone()) {
        details = details.child(div().text_color(theme.danger).child(error));
    }
    if activity != Activity::Removing
        && let Some((text, line)) = report.and_then(path_hint)
    {
        details = details
            .child(div().text_color(theme.foreground).child(text))
            .children(line.map(|line| render_path_line(line, cx)));
    }
    div()
        .rounded_md()
        .bg(theme.sidebar)
        .child(ws.render_setting_row(label, tr!("settings.cli_command.description"), actions, cx))
        .child(details)
}

/// The line for the shell's settings, with a button that copies it.
fn render_path_line(line: &'static str, cx: &Context<'_, CresoWorkspace>) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .px_2()
                .py_1()
                .rounded_sm()
                .bg(theme.background)
                .font_family(theme.mono_font_family.clone())
                .text_color(theme.foreground)
                .child(line),
        )
        .child(
            Button::new("settings-copy-cresocli-path")
                .small()
                .label(tr!("common.copy"))
                .on_click(cx.listener(move |ws, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(line.to_owned()));
                    ws.set_info(tr!("settings.cli_command.path_line_copied"));
                    cx.notify();
                })),
        )
}
