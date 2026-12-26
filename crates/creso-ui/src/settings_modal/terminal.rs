//! Integrated terminal display and local shell preferences.

use creso_core::config::TerminalSettings;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{Context, Div, ParentElement, PathPromptOptions, Styled, Window, div, rems};

use super::section::SettingsSection;
use crate::workspace::CresoWorkspace;

pub(super) fn render_settings_terminal(
    ws: &CresoWorkspace,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let mut section = SettingsSection::new(
        tr_key!("settings.terminal.integrated_terminal"),
        query,
        &["pty"],
    );
    section.row(
        tr_key!("settings.terminal.shell"),
        &["terminal_shell", "bash", "zsh", "fish", "shell path"],
        |label| terminal_shell_row(ws, label, cx),
    );
    section.row(
        tr_key!("settings.shared.terminal_font_size"),
        &["terminal.font_size", "text size"],
        |label| terminal_font_row(ws, label, cx),
    );
    section.row(
        tr_key!("settings.terminal.scrollback"),
        &["terminal.scrollback", "history", "lines", "buffer"],
        |label| terminal_scrollback_row(ws, label, cx),
    );
    section.finish(cx.theme().muted_foreground)
}

fn terminal_shell_row(
    ws: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let shell = &ws.config.terminal_shell;
    let name = if shell.is_empty() {
        tr!("settings.terminal.system_default")
    } else {
        shell.as_str()
    };
    let mut buttons = div()
        .flex()
        .gap_1()
        .child(CresoWorkspace::render_step_button(
            "settings-terminal-shell",
            tr!("settings.terminal.choose"),
            cx,
            |_, window, cx| choose_terminal_shell(window, cx),
        ));
    if !shell.is_empty() {
        buttons = buttons.child(CresoWorkspace::render_step_button(
            "settings-terminal-shell-reset",
            tr!("common.reset"),
            cx,
            |ws, window, cx| {
                ws.config.terminal_shell.clear();
                terminal_settings_changed(ws, window, cx);
            },
        ));
    }
    ws.render_setting_row(
        label,
        tr!(
            "settings.terminal.applies_to_new_local_interactive_tabs",
            name
        ),
        buttons,
        cx,
    )
}

fn terminal_font_row(
    ws: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let size = ws.config.terminal.font_size;
    ws.render_setting_row(
        label,
        tr!("settings.terminal.text_size_before_interface_zoom"),
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(CresoWorkspace::render_step_button(
                "settings-terminal-smaller",
                "−",
                cx,
                move |ws, window, cx| set_terminal_font(ws, size - 0.5, window, cx),
            ))
            .child(
                div()
                    .w(rems(3.5))
                    .flex()
                    .justify_center()
                    .text_xs()
                    .child(tr!("settings.terminal.px", size)),
            )
            .child(CresoWorkspace::render_step_button(
                "settings-terminal-larger",
                "+",
                cx,
                move |ws, window, cx| set_terminal_font(ws, size + 0.5, window, cx),
            ))
            .child(CresoWorkspace::render_step_button(
                "settings-terminal-font-reset",
                tr!("common.reset"),
                cx,
                |ws, window, cx| {
                    set_terminal_font(ws, TerminalSettings::default().font_size, window, cx);
                },
            )),
        cx,
    )
}

fn terminal_scrollback_row(
    ws: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let choices = [
        0,
        1_000,
        TerminalSettings::DEFAULT_SCROLLBACK,
        10_000,
        20_000,
        TerminalSettings::MAX_SCROLLBACK,
    ]
    .into_iter()
    .map(|lines| {
        (
            lines.to_string(),
            match lines {
                0 => tr!("settings.shared.off").to_owned(),
                TerminalSettings::DEFAULT_SCROLLBACK => tr!("settings.terminal.default", lines),
                _ => lines.to_string(),
            },
        )
    })
    .collect();
    ws.render_setting_row(
        label,
        tr!("settings.terminal.lines_of_history_kept_above_the"),
        CresoWorkspace::choice_menu(
            "settings-terminal-scrollback",
            choices,
            &ws.config.terminal.scrollback.to_string(),
            cx,
            |ws, value, window, cx| {
                if let Ok(lines) = value.parse() {
                    ws.config.terminal.scrollback = lines;
                    terminal_settings_changed(ws, window, cx);
                }
            },
        ),
        cx,
    )
}

fn set_terminal_font(
    ws: &mut CresoWorkspace,
    size: f32,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.config.terminal.font_size = size;
    ws.config.terminal.clamp_values();
    terminal_settings_changed(ws, window, cx);
}

fn terminal_settings_changed(
    ws: &CresoWorkspace,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.sync_terminal_grid_size(window, cx);
    ws.persist_config_async(cx);
    cx.notify();
}

fn choose_terminal_shell(window: &Window, cx: &Context<'_, CresoWorkspace>) {
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(tr!("settings.terminal.choose_shell_executable").into()),
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = receiver.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let shell = cx
            .background_executor()
            .spawn(async move { shell_executable(&path).map(str::to_owned) })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            if let Some(shell) = shell {
                ws.config.terminal_shell = shell;
                terminal_settings_changed(ws, window, cx);
            } else {
                ws.set_error(tr!("settings.terminal.choose_an_executable_shell_file"));
                cx.notify();
            }
        });
    })
    .detach();
}

#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn shell_executable(path: &std::path::Path) -> Option<&str> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || !path.is_absolute() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if metadata.permissions().mode() & 0o111 == 0 {
            return None;
        }
    }
    path.to_str()
}

#[cfg(all(test, unix))]
mod tests {
    use super::shell_executable;
    use std::path::Path;

    #[test]
    fn shell_picker_only_accepts_executable_files() {
        assert_eq!(shell_executable(Path::new("/bin/sh")), Some("/bin/sh"));
        assert_eq!(shell_executable(Path::new("/bin")), None);
        assert_eq!(shell_executable(Path::new("/etc/hosts")), None);
    }
}
