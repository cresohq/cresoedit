//! Asks once per project whether its own formatter (`node_modules/.bin/prettier`) may run, and
//! stores the answer in the local part of `config.toml`.
//!
//! A cloned repository can ship any program under that name, so CresoEdit does not run it until
//! the user allowed it. Nothing here exists until a format stops at such a binary.

use std::path::{Path, PathBuf};

use creso_core::DocumentId;
use creso_core::formatter::{LocalFormatterChoice, local_formatter_key};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{Context, FocusHandle, ParentElement, Stateful, Styled, Window, div};

use super::FormatTrigger;
use crate::modals::{ActiveModal, modal_card};
use crate::workspace::CresoWorkspace;

const CARD_WIDTH_PX: f32 = 480.0;

/// A project formatter the user has not decided on.
pub(super) struct LocalToolRequest {
    pub(super) tool: &'static str,
    pub(super) binary: PathBuf,
    /// The folder the answer is stored for.
    pub(super) scope: PathBuf,
}

/// State of the open "Run this project's formatter?" modal.
pub(crate) struct LocalFormatterPrompt {
    doc_id: DocumentId,
    trigger: FormatTrigger,
    request: LocalToolRequest,
    focus_handle: FocusHandle,
}

/// Opens the modal for `request`, found while formatting `doc_id`. Never replaces another modal.
pub(super) fn open_local_formatter_prompt(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    trigger: FormatTrigger,
    request: LocalToolRequest,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if ws.modal.active.is_some() {
        return;
    }
    let focus_handle = cx.focus_handle();
    let prompt = LocalFormatterPrompt {
        doc_id,
        trigger,
        request,
        focus_handle: focus_handle.clone(),
    };
    ws.present_modal(
        ActiveModal::LocalFormatter(Box::new(prompt)),
        Some(focus_handle),
        window,
        cx,
    );
}

/// Stores `choice` for the project of the open modal, closes it, and formats the document again:
/// with the project's formatter when allowed, with the installed one when denied.
fn answer(
    ws: &mut CresoWorkspace,
    choice: LocalFormatterChoice,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(ActiveModal::LocalFormatter(prompt)) = ws.modal.active.take() else {
        return;
    };
    let LocalFormatterPrompt {
        doc_id,
        trigger,
        request,
        ..
    } = *prompt;
    ws.config
        .local_formatters
        .insert(local_formatter_key(&request.scope), choice);
    ws.persist_config_async(cx);
    ws.dismiss_modal(window, cx);
    let tool = request.tool;
    ws.set_info(match choice {
        LocalFormatterChoice::Allow => format!("Allowed this project's own {tool}"),
        LocalFormatterChoice::Deny => format!("This project formats with the installed {tool}"),
    });
    // A save already went through unformatted: format and save again. A tab closed by Save &
    // Close is gone, and nothing is formatted.
    let retry = match trigger {
        FormatTrigger::Manual => FormatTrigger::Manual,
        FormatTrigger::Save { .. } => FormatTrigger::Save { close_after: false },
    };
    ws.start_format(doc_id, retry, window, cx);
}

/// The project's name for the modal: its folder name, else the whole path.
fn project_name(scope: &Path) -> String {
    scope.file_name().map_or_else(
        || scope.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// The modal card for `prompt`.
pub(crate) fn render_local_formatter_card(
    prompt: &LocalFormatterPrompt,
    cx: &Context<'_, CresoWorkspace>,
) -> Stateful<gpui_kit::Div> {
    let theme = cx.theme();
    let LocalToolRequest {
        tool,
        binary,
        scope,
    } = &prompt.request;
    let title = format!("Run this project's {tool}?");
    let intro = format!(
        "“{}” comes with its own {tool}. It is a program from the project's files and runs \
         with your permissions.",
        project_name(scope)
    );
    let advice = format!(
        "Allow it only if you trust this project. Don't Allow formats with the {tool} \
         installed on this computer. CresoEdit remembers your answer for this project."
    );
    let body = div()
        .flex()
        .flex_col()
        .gap_2()
        .px_4()
        .py_3()
        .text_xs()
        .child(div().child(intro))
        .child(
            div()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(theme.secondary)
                .font_family(theme.mono_font_family.clone())
                .child(binary.display().to_string()),
        )
        .child(div().text_color(theme.muted_foreground).child(advice));
    let footer = div()
        .flex()
        .justify_end()
        .gap_2()
        .px_4()
        .py_2p5()
        .border_t_1()
        .border_color(theme.border)
        .child(
            Button::new("local-formatter-cancel")
                .small()
                .ghost()
                .label("Cancel")
                .on_click(cx.listener(|ws, _, window, cx| ws.dismiss_modal(window, cx))),
        )
        .child(
            Button::new("local-formatter-deny")
                .small()
                .label("Don't Allow")
                .on_click(cx.listener(|ws, _, window, cx| {
                    answer(ws, LocalFormatterChoice::Deny, window, cx);
                })),
        )
        .child(
            Button::new("local-formatter-allow")
                .small()
                .primary()
                .label("Allow")
                .on_click(cx.listener(|ws, _, window, cx| {
                    answer(ws, LocalFormatterChoice::Allow, window, cx);
                })),
        );
    modal_card(
        "local-formatter-card",
        CARD_WIDTH_PX,
        title,
        None,
        Some(&prompt.focus_handle),
        cx,
    )
    .child(body)
    .child(footer)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::project_name;

    #[test]
    fn names_the_project_by_its_folder() {
        assert_eq!(project_name(Path::new("/Users/ada/clone")), "clone");
        assert_eq!(project_name(Path::new("/")), "/");
    }
}
