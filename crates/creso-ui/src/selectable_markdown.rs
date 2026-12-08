//! Selectable Markdown shared by the agent chat and Creso Pilot: clickable links and a 1-click
//! Copy control on every fenced code block.

use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::text::CodeBlock;
use gpui_kit::component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
    text::{TextView, TextViewState},
};
use gpui_kit::{
    App, ClipboardItem, Div, Entity, InteractiveElement as _, ParentElement, Styled, WeakEntity,
    div, px,
};

use crate::agent_panel::open_agent_markdown_link;
use crate::workspace::CresoWorkspace;

/// Selectable Markdown with clickable links (web URLs and local paths) and a Copy control on
/// every fenced code block (the language label is kept: gpui replaces the default lang badge
/// when custom code-block actions are set).
///
/// Pass the same `SharedString` on every render: the view only re-parses when the text changes.
pub(crate) fn selectable_markdown_view(
    id: impl Into<gpui_kit::ElementId>,
    markdown: impl Into<gpui_kit::SharedString>,
    ws: &WeakEntity<CresoWorkspace>,
) -> TextView {
    with_markdown_actions(TextView::markdown(id, markdown), ws)
}

/// [`selectable_markdown_view`] of a state its owner keeps (and sets the text of) itself.
pub(crate) fn selectable_markdown_state_view(
    state: &Entity<TextViewState>,
    ws: &WeakEntity<CresoWorkspace>,
) -> TextView {
    with_markdown_actions(TextView::new(state), ws)
}

fn with_markdown_actions(view: TextView, ws: &WeakEntity<CresoWorkspace>) -> TextView {
    let ws_links = ws.clone();
    let ws_copy = ws.clone();
    view.selectable(true)
        .on_link_click(move |url, _, window, cx| {
            open_agent_markdown_link(&ws_links, url.as_ref(), window, cx);
        })
        .code_block_actions(move |code_block, _, cx| {
            code_block_copy_actions(code_block, &ws_copy, cx)
        })
}

/// Corner actions for a fenced code block: language label + Copy button. Copy puts exactly the
/// code on the clipboard (no fences, no language tag) and shows a short notice.
fn code_block_copy_actions(
    code_block: &CodeBlock,
    ws: &WeakEntity<CresoWorkspace>,
    cx: &App,
) -> Div {
    let code = code_block.code().to_string();
    let muted = cx.theme().muted_foreground;
    let ws = ws.clone();

    let mut row = div().flex().flex_row().items_center().gap_1();
    if let Some(lang) = code_block.lang().filter(|lang| !lang.is_empty()) {
        row = row.child(
            div()
                .text_xs()
                .line_height(px(16.))
                .text_color(muted)
                .child(lang),
        );
    }
    row.child(
        div()
            .debug_selector(|| String::from("markdown-code-copy"))
            .child(copy_button(code, ws)),
    )
}

/// The Copy button of a code block.
fn copy_button(code: String, ws: WeakEntity<CresoWorkspace>) -> Button {
    Button::new("copy")
        .xsmall()
        .ghost()
        .icon(Icon::new(LucideIcon::Copy).xsmall())
        .tooltip("Copy code")
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
            let _ = ws.update(cx, |this, cx| {
                this.set_info("Copied code to clipboard.");
                cx.notify();
            });
        })
}
