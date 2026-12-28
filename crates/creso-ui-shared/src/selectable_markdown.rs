//! Selectable Markdown with clickable links and a Copy control on fenced code blocks.

use std::sync::Arc;

use creso_kit::assets::IconName as LucideIcon;
use creso_kit::base::text::CodeBlock;
use creso_kit::component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
    text::{TextView, TextViewState},
};
use creso_kit::{
    App, ClipboardItem, Div, Entity, InteractiveElement as _, ParentElement, Styled, Window, div,
    rems,
};

type OpenLink = Arc<dyn Fn(&str, &mut Window, &mut App) + Send + Sync>;
type Copied = Arc<dyn Fn(&mut App) + Send + Sync>;

/// Host actions for a selectable Markdown view.
#[derive(Clone)]
pub struct MarkdownActions {
    open_link: OpenLink,
    copied: Copied,
}

impl std::fmt::Debug for MarkdownActions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MarkdownActions")
            .finish_non_exhaustive()
    }
}

impl MarkdownActions {
    /// Handles link activation and feedback after copying code.
    pub fn new(
        open_link: impl Fn(&str, &mut Window, &mut App) + Send + Sync + 'static,
        copied: impl Fn(&mut App) + Send + Sync + 'static,
    ) -> Self {
        Self {
            open_link: Arc::new(open_link),
            copied: Arc::new(copied),
        }
    }

    /// Builds a Markdown view with this host's reusable actions.
    pub fn view(
        &self,
        id: impl Into<creso_kit::ElementId>,
        markdown: impl Into<creso_kit::SharedString>,
    ) -> TextView {
        let open_link = Arc::clone(&self.open_link);
        let copied = Arc::clone(&self.copied);
        selectable_markdown_view(
            id,
            markdown,
            move |url, window, cx| open_link(url, window, cx),
            move |cx| copied(cx),
        )
    }
}

/// Builds selectable Markdown with clickable links and code block Copy controls.
///
/// The Copy control keeps the language label, which GPUI omits when custom actions are set.
///
/// Pass the same `SharedString` on every render: the view only re-parses when the text changes.
pub fn selectable_markdown_view(
    id: impl Into<creso_kit::ElementId>,
    markdown: impl Into<creso_kit::SharedString>,
    open_link: impl Fn(&str, &mut Window, &mut App) + Send + Sync + 'static,
    copied: impl Fn(&mut App) + Clone + Send + Sync + 'static,
) -> TextView {
    with_markdown_actions(TextView::markdown(id, markdown), open_link, copied)
}

/// [`selectable_markdown_view`] of a state its owner keeps (and sets the text of) itself: the long
/// and the streamed bodies of a chat, of which only the blocks in view are laid out.
pub fn selectable_markdown_state_view(
    state: &Entity<TextViewState>,
    open_link: impl Fn(&str, &mut Window, &mut App) + Send + Sync + 'static,
    copied: impl Fn(&mut App) + Clone + Send + Sync + 'static,
) -> TextView {
    with_markdown_actions(TextView::new(state), open_link, copied).skip_offscreen_blocks(true)
}

fn with_markdown_actions(
    view: TextView,
    open_link: impl Fn(&str, &mut Window, &mut App) + Send + Sync + 'static,
    copied: impl Fn(&mut App) + Clone + Send + Sync + 'static,
) -> TextView {
    view.selectable(true)
        .on_link_click(move |url, _, window, cx| {
            open_link(url.as_ref(), window, cx);
        })
        .code_block_actions(move |code_block, _, cx| {
            code_block_copy_actions(code_block, copied.clone(), cx)
        })
}

/// Corner actions for a fenced code block: language label + Copy button. Copy puts exactly the
/// code on the clipboard (no fences, no language tag) and shows a short notice.
fn code_block_copy_actions(
    code_block: &CodeBlock,
    copied: impl Fn(&mut App) + 'static,
    cx: &App,
) -> Div {
    let code = code_block.code().to_string();
    let muted = cx.theme().muted_foreground;

    let mut row = div().flex().flex_row().items_center().gap_1();
    if let Some(lang) = code_block.lang().filter(|lang| !lang.is_empty()) {
        row = row.child(
            div()
                .text_xs()
                // As tall as the `xsmall` Copy button, so the row stays one
                // control high at every zoom and clear of the first code line.
                .line_height(rems(1.25))
                .text_color(muted)
                .child(lang),
        );
    }
    row.child(
        div()
            .debug_selector(|| String::from("markdown-code-copy"))
            .child(copy_button(code, copied)),
    )
}

/// The Copy button of a code block.
fn copy_button(code: String, copied: impl Fn(&mut App) + 'static) -> Button {
    Button::new("copy")
        .xsmall()
        .ghost()
        .icon(Icon::new(LucideIcon::Copy).xsmall())
        .tooltip(tr!("shared.selectable_markdown.copy_code"))
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
            copied(cx);
        })
}
