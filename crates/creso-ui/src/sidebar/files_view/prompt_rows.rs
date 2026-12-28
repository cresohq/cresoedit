//! Explorer rows holding the inline input for creating or renaming an entry.

use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::input::Input;
use creso_kit::component::{ActiveTheme, Icon, Sizable};
use creso_kit::{
    AnyElement, App, Div, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px, rems,
};

use super::super::depth_indent_rems;
use super::super::explorer_model::ExplorerModel;
use super::super::indent::TREE_ROW_HEIGHT_REMS;
use super::super::prompt_window::{
    PromptListItem, PromptListSlot, prompt_list_len, prompt_list_slots, tree_row_height,
    visible_positions,
};
use super::FilesView;
use crate::workspace::sidebar::inline_prompt_placement;
use crate::workspace::{CresoWorkspace, ExplorerPromptKind};

impl FilesView {
    pub(super) fn render_inline_prompt_list(
        &self,
        model: &ExplorerModel,
        window: &Window,
        cx: &App,
    ) -> Option<AnyElement> {
        let prompt = model.prompt.as_ref()?;
        let project = model.project.as_ref()?;
        let rows = model.rows();
        let placement =
            inline_prompt_placement(rows, &project.root, prompt.kind, &prompt.target_path)?;

        // Mount the input in the regular layout and share the virtual list's scroll offset.
        let scroll = model.scroll.0.borrow().base_handle.clone();
        let row_height = tree_row_height(window);
        let viewport = scroll.bounds().size.height;
        let viewport = if viewport > px(0.0) {
            viewport
        } else {
            window.viewport_size().height
        };
        // Build only the rows near the viewport; a scroll redraws this view.
        let len = prompt_list_len(rows.len(), placement);
        let visible = visible_positions(
            len,
            f32::from(row_height),
            -f32::from(scroll.offset().y),
            f32::from(viewport),
        );
        let mut list = div()
            .id("file-tree-inline-prompt")
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&scroll);

        for slot in prompt_list_slots(len, visible, placement.index, placement) {
            let element = match slot {
                PromptListSlot::Gap(count) => {
                    #[expect(
                        clippy::cast_precision_loss,
                        reason = "spacer heights only need pixel precision"
                    )]
                    let height = row_height * count as f32;
                    Some(div().flex_shrink_0().h(height).into_any_element())
                }
                PromptListSlot::Item(PromptListItem::Row(index)) => rows
                    .get(index)
                    .map(|row| self.render_tree_row(model, index, row, model.row_state(row), cx)),
                PromptListSlot::Item(PromptListItem::Prompt {
                    replaces: Some(index),
                }) => rows.get(index).map(|row| {
                    render_prompt_row(
                        model,
                        ("tree-row-rename", index).into(),
                        row.depth,
                        model.icons.tree(row, cx),
                        cx,
                    )
                }),
                PromptListSlot::Item(PromptListItem::Prompt { replaces: None }) => {
                    Some(render_create_row(model, placement.depth, prompt.kind, cx))
                }
            };
            list = list.children(element);
        }
        Some(list.into_any_element())
    }
}

/// The icon cell at the start of an Explorer row.
pub(super) fn icon_slot(icon: AnyElement) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .mt(rems(0.0625))
        .child(icon)
}

/// The inline input for a new entry, at the depth it will appear.
fn render_create_row(
    model: &ExplorerModel,
    depth: usize,
    kind: ExplorerPromptKind,
    cx: &App,
) -> AnyElement {
    let icon = match kind {
        ExplorerPromptKind::NewDirectory => LucideIcon::FolderPlus,
        ExplorerPromptKind::NewFile | ExplorerPromptKind::Rename => LucideIcon::FilePlus,
    };
    render_prompt_row(
        model,
        "tree-row-create".into(),
        depth,
        Icon::new(icon).text_sm().into_any_element(),
        cx,
    )
}

/// A row holding the inline input, in place of an entry being renamed or where a new one goes.
fn render_prompt_row(
    model: &ExplorerModel,
    id: creso_kit::ElementId,
    depth: usize,
    icon: AnyElement,
    cx: &App,
) -> AnyElement {
    let Some(prompt) = model.prompt.as_ref() else {
        return div().into_any_element();
    };
    let theme = cx.theme();
    CresoWorkspace::attach_indent_guides(
        div()
            .id(id)
            .h(rems(TREE_ROW_HEIGHT_REMS))
            .flex_shrink_0()
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .pl(depth_indent_rems(depth))
            .pr_1()
            .py_0p5()
            .rounded_sm()
            .border_1()
            .border_color(theme.primary)
            .bg(theme.sidebar_accent)
            .gap_1p5(),
        depth,
        theme.border.opacity(0.65),
    )
    .child(icon_slot(icon))
    .child(
        div()
            .flex_1()
            .min_w(px(0.0))
            .child(Input::new(&prompt.input).small()),
    )
    .into_any_element()
}
