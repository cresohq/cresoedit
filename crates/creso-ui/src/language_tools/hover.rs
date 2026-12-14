//! Hover text of language tools: the message of a problem under the pointer, or what the
//! extension answers for the position.

use creso_core::DocumentId;
use creso_extension_api::language::{Diagnostic, Hover as ToolHover, Severity};
use gpui_kit::{App, WeakEntity};
use lsp_types::{Hover, HoverContents, MarkupContent, MarkupKind};

use super::worker::Command;
use crate::workspace::CresoWorkspace;

/// What the language tool of an editor has for a hover.
pub(crate) enum HoverRequest {
    /// No tool, or nothing at this position.
    None,
    /// The messages of the problems at the position.
    Ready(Hover),
    /// The extension was asked; the answer arrives on this channel.
    Pending(async_channel::Receiver<Option<ToolHover>>),
}

/// Looks up the hover for `offset` in the editor of `doc_id`. Cheap: asks the extension only
/// when no problem is there and the extension answers hovers.
pub(crate) fn request(
    workspace: &WeakEntity<CresoWorkspace>,
    doc_id: DocumentId,
    offset: usize,
    cx: &App,
) -> HoverRequest {
    let Some(entity) = workspace.upgrade() else {
        return HoverRequest::None;
    };
    let ws = entity.read(cx);
    let Some(tools) = ws
        .editors
        .get(&doc_id)
        .and_then(|slot| slot.language.as_ref())
    else {
        return HoverRequest::None;
    };
    let messages: Vec<String> = tools
        .diagnostics
        .at(offset)
        .map(|(_, item)| message(item, &tools.extension))
        .collect();
    if !messages.is_empty() {
        return HoverRequest::Ready(plain(messages.join("\n\n")));
    }
    // The extension's text must be at the editor's revision to answer for this offset.
    if tools.has_pending() || !tools.host.answers_hover() {
        return HoverRequest::None;
    }
    let (reply, receiver) = async_channel::bounded(1);
    tools.send(Command::Hover {
        document: tools.document,
        revision: tools.diagnostics.revision(),
        offset,
        reply,
    });
    HoverRequest::Pending(receiver)
}

/// One problem as hover text: severity, message, rule and extension.
fn message(item: &Diagnostic, extension: &str) -> String {
    let severity = match item.severity {
        Severity::Error => "Error",
        Severity::Warning => "Warning",
        Severity::Info => "Info",
        Severity::Hint => "Hint",
    };
    let source = item.code.as_ref().map_or_else(
        || extension.to_owned(),
        |code| format!("{extension} ({code})"),
    );
    format!("{severity}: {}\n{source}", item.message)
}

const fn plain(value: String) -> Hover {
    Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::PlainText,
            value,
        }),
        range: None,
    }
}

/// The extension's answer as an editor hover.
pub(crate) fn from_tool(hover: ToolHover) -> Hover {
    if hover.markdown {
        Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: hover.text,
            }),
            range: None,
        }
    } else {
        plain(hover.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problems_show_severity_message_rule_and_extension() {
        let item = Diagnostic {
            range: 0..1,
            severity: Severity::Warning,
            message: "Trailing whitespace".into(),
            code: Some("trailing-whitespace".into()),
            fixes: Vec::new(),
        };
        assert_eq!(
            message(&item, "Lint"),
            "Warning: Trailing whitespace\nLint (trailing-whitespace)"
        );
        let markdown = from_tool(ToolHover {
            text: "**x**".into(),
            markdown: true,
        });
        assert!(matches!(
            markdown.contents,
            HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                ..
            })
        ));
    }
}
