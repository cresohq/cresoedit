//! Explorer rows holding the inline input for creating or renaming an entry.

use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, App, Div, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px, rems,
};

use super::super::depth_indent_rems;
use super::super::explorer_model::ExplorerModel;
use super::super::indent::TREE_ROW_HEIGHT_REMS;
use super::FilesView;
use crate::workspace::sidebar::inline_prompt_placement;
use crate::workspace::{CresoWorkspace, ExplorerPromptKind};

impl FilesView {
    pub(super) fn render_inline_prompt_list(
        &self,
        model: &ExplorerModel,
        cx: &App,
    ) -> Option<AnyElement> {
        let prompt = model.prompt.as_ref()?;
        let project = model.project.as_ref()?;
        let rows = model.rows();
        let placement =
            inline_prompt_placement(rows, &project.root, prompt.kind, &prompt.target_path)?;

        // Mount the input in the regular layout and share the virtual list's scroll offset.
        let scroll = model.scroll.0.borrow().base_handle.clone();
        let mut list = div()
            .id("file-tree-inline-prompt")
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&scroll);

        for (index, row) in rows.iter().enumerate() {
            if index == placement.index {
                if placement.replaces_row {
                    list = list.child(render_prompt_row(
                        model,
                        ("tree-row-rename", index).into(),
                        row.depth,
                        model.icons.tree(row, cx),
                        cx,
                    ));
                    continue;
                }
                list = list.child(render_create_row(model, placement.depth, prompt.kind, cx));
            }
            list = list.child(self.render_tree_row(model, index, row, model.row_state(row), cx));
        }
        if !placement.replaces_row && placement.index == rows.len() {
            list = list.child(render_create_row(model, placement.depth, prompt.kind, cx));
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
    id: gpui_kit::ElementId,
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
