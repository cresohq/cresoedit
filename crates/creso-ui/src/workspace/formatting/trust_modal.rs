//! Asks once per project whether its own formatter (`node_modules/.bin/prettier`) and a
//! formatter config that runs code (`prettier.config.js`, plugins) may run, and stores the answer
//! in the local part of `config.toml`.
//!
//! A cloned repository can ship any program under that name, and Prettier runs a JavaScript
//! config even when the Prettier installed on the computer formats. CresoEdit runs neither until
//! the user allowed it. Nothing here exists until a format stops at such a binary or config.

use std::path::{Path, PathBuf};

use creso_core::DocumentId;
use creso_core::formatter::{LocalFormatterChoice, ProjectCode, local_formatter_key};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{Context, FocusHandle, ParentElement, Stateful, Styled, Window, div};

use super::FormatTrigger;
use crate::modals::{ActiveModal, modal_card};
use crate::workspace::CresoWorkspace;

const CARD_WIDTH_PX: f32 = 480.0;

/// A project formatter or formatter config the user has not decided on.
pub(super) struct LocalToolRequest {
    pub(super) tool: &'static str,
    pub(super) kind: ProjectCode,
    /// The project's executable or config file.
    pub(super) path: PathBuf,
    /// The folder the answer is stored for.
    pub(super) scope: PathBuf,
}

/// The modal's texts for `request`.
struct PromptText {
    title: String,
    intro: String,
    advice: String,
}

fn prompt_text(request: &LocalToolRequest) -> PromptText {
    let tool = request.tool;
    let project = project_name(&request.scope);
    let (title, intro, deny) = match request.kind {
        ProjectCode::Binary => (
            format!("Run this project's {tool}?"),
            format!(
                "“{project}” comes with its own {tool}. It is a program from the project's files \
                 and runs with your permissions."
            ),
            format!(
                "Don't Allow formats with the {tool} installed on this computer and without \
                 project settings that run code."
            ),
        ),
        ProjectCode::Config => (
            format!("Load this project's {tool} config?"),
            format!(
                "“{project}” has a {tool} config that runs code from the project's files (a \
                 script or plugins) with your permissions, also with the {tool} installed on \
                 this computer."
            ),
            format!("Don't Allow formats without the project's {tool} settings."),
        ),
    };
    let advice = format!(
        "Allow it only if you trust this project. {deny} CresoEdit remembers your answer for \
         this project."
    );
    PromptText {
        title,
        intro,
        advice,
    }
}

/// The status message after the user answered about `kind`.
fn answer_message(tool: &str, kind: ProjectCode, choice: LocalFormatterChoice) -> String {
    match (kind, choice) {
        (ProjectCode::Binary, LocalFormatterChoice::Allow) => {
            format!("Allowed this project's own {tool}")
        }
        (ProjectCode::Binary, LocalFormatterChoice::Deny) => {
            format!("This project formats with the installed {tool}")
        }
        (ProjectCode::Config, LocalFormatterChoice::Allow) => {
            format!("Allowed this project's {tool} config")
        }
        (ProjectCode::Config, LocalFormatterChoice::Deny) => {
            format!("This project formats without its {tool} config")
        }
    }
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
/// with the project's formatter and config when allowed, with the installed one and without
/// configs that run code when denied.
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
    ws.set_held_info(answer_message(request.tool, request.kind, choice));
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
    let PromptText {
        title,
        intro,
        advice,
    } = prompt_text(&prompt.request);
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
                .child(creso_ssh::path::plain(&prompt.request.path)),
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

    use creso_core::formatter::{LocalFormatterChoice, ProjectCode};

    use super::{LocalToolRequest, answer_message, project_name, prompt_text};

    #[test]
    fn names_the_project_by_its_folder() {
        assert_eq!(project_name(Path::new("/Users/ada/clone")), "clone");
        assert_eq!(project_name(Path::new("/")), "/");
    }

    #[test]
    fn a_config_prompt_asks_about_the_config_not_a_program() {
        let request = |kind| LocalToolRequest {
            tool: "prettier",
            kind,
            path: "/Users/ada/clone/prettier.config.js".into(),
            scope: "/Users/ada/clone".into(),
        };
        let config = prompt_text(&request(ProjectCode::Config));
        assert_eq!(config.title, "Load this project's prettier config?");
        assert!(config.intro.starts_with("“clone” has a prettier config"));
        assert!(
            config
                .advice
                .contains("without the project's prettier settings")
        );
        let binary = prompt_text(&request(ProjectCode::Binary));
        assert_eq!(binary.title, "Run this project's prettier?");
        assert!(binary.advice.contains("installed on this computer"));
        assert_eq!(
            answer_message("prettier", ProjectCode::Config, LocalFormatterChoice::Deny),
            "This project formats without its prettier config"
        );
    }
}
