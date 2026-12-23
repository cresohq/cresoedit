//! What the Git panel shows instead of a repository: a hint to open one, or how to allow a
//! repository Git does not trust yet.

use creso_git::UntrustedRepository;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme, Sizable as _};
use gpui_kit::{
    App, ClipboardItem, Div, FontWeight, InteractiveElement as _, ParentElement, SharedString,
    Styled, div,
};

use super::view::GitPanelCx;

impl GitPanelCx<'_> {
    pub(super) fn render_no_repository(&self, cx: &App) -> Div {
        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .gap_2()
            .text_xs()
            .text_color(cx.theme().muted_foreground);
        if let Some(untrusted) = self.model.untrusted.as_deref() {
            return render_untrusted(body, untrusted, cx);
        }
        body.child(if self.model.has_project {
            SharedString::from("No Git repository in this project folder.")
        } else {
            creso_ui_shared::actions::shortcut_text(
                "Open a project with {open_folder} or drag in a folder to use Git.",
            )
        })
    }
}

fn render_untrusted(body: Div, untrusted: &UntrustedRepository, cx: &App) -> Div {
    let theme = cx.theme();
    let command = untrusted.trust_command.clone();
    body.child(
        div()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.foreground)
            .child("Git does not trust this folder yet"),
    )
    .child(
        "Another user owns it, or it is on a network share, so Git does not open its repository.",
    )
    .child(run_hint(creso_ssh::host_of(&untrusted.path)))
    .child(
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(theme.secondary)
            .text_color(theme.foreground)
            .font_family(theme.mono_font_family.clone())
            .child(command.clone()),
    )
    .child(
        div().flex().child(
            Button::new("git-copy-trust-command")
                .xsmall()
                .outline()
                .label("Copy Command")
                .debug_selector(|| "git-copy-trust-command".into())
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
                }),
        ),
    )
}

/// Where to run the command: an SSH project's Git reads the configuration on its host.
fn run_hint(host: Option<&str>) -> String {
    let place = host.map_or_else(String::new, |host| format!(" on {host}"));
    format!("If you trust the folder, run this command in a terminal{place}:")
}

#[cfg(test)]
mod tests {
    use super::run_hint;

    #[test]
    fn the_hint_names_the_host_of_an_ssh_project() {
        assert_eq!(
            run_hint(None),
            "If you trust the folder, run this command in a terminal:"
        );
        assert_eq!(
            run_hint(Some("devbox")),
            "If you trust the folder, run this command in a terminal on devbox:"
        );
    }
}
