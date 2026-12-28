//! Sidebar panel of an extension tree view.

use std::collections::HashSet;

use creso_kit::assets::IconName;
use creso_kit::component::{ActiveTheme, Icon, Sizable};
use creso_kit::{
    Context, Div, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px, rems,
};

use super::model::{self, TreeRow, ViewKey, ViewState};
use super::{activate_extension_view, refresh_extension_view, toggle_extension_view_item};
use crate::sidebar::depth_indent_rems;
use crate::workspace::CresoWorkspace;
use crate::workspace::extensions::panel::{header, icon_button, message, panel, scroll_list};

/// The open tree view, or `None` when the sidebar shows a panel or document provider.
pub(crate) fn render_extension_view_panel(
    ws: &CresoWorkspace,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let (key, title, state) = active_extension_tree(ws)?;
    let refresh_key = key.clone();
    let heading = header(title).child(
        icon_button(
            "extension-view-refresh",
            IconName::RefreshCw,
            tr!("common.refresh"),
        )
        .on_click(cx.listener(move |ws, _, _, cx| {
            refresh_extension_view(ws, &refresh_key, cx);
        })),
    );
    let content = panel().child(heading);
    let body = match state {
        None | Some(ViewState::Loading) => message(tr!("common.loading"), cx),
        Some(ViewState::Failed(error)) => message(error, cx),
        Some(ViewState::Ready(model)) => match super::tree_items(model) {
            None => message(tr!("extensions.tree.this_view_returned_no_tree"), cx),
            Some((items, empty)) if items.is_empty() => message(
                empty.map_or_else(|| tr!("extensions.shared.nothing_to_show"), String::as_str),
                cx,
            ),
            Some((items, _)) => {
                let empty = std::collections::HashSet::new();
                let toggled = extension_tree_toggled(ws, key).unwrap_or(&empty);
                let rows = model::tree_rows(items, toggled);
                return Some(
                    content.child(
                        scroll_list("extension-view-rows").children(
                            rows.into_iter()
                                .enumerate()
                                .map(|(index, row)| render_view_row(key, index, row, cx)),
                        ),
                    ),
                );
            }
        },
    };
    Some(content.child(body))
}

fn render_view_row(
    key: &ViewKey,
    index: usize,
    row: TreeRow,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement {
    let theme = cx.theme();
    let hover = theme.sidebar_accent;
    let disclosure = div()
        .w(rems(0.875))
        .flex_shrink_0()
        .children(row.has_children.then(|| {
            Icon::new(if row.expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .xsmall()
        }));
    let click_key = key.clone();
    let id = row.id.clone();
    let has_children = row.has_children;
    let element = div()
        .id(SharedString::from(format!("extension-view-row-{index}")))
        .relative()
        .flex()
        .items_center()
        .gap_1p5()
        .pl(depth_indent_rems(row.depth))
        .pr_1()
        .py_0p5()
        .rounded_sm()
        .text_color(theme.foreground)
        .hover(move |style| style.bg(hover))
        .cursor_pointer()
        .on_click(cx.listener(move |ws, _, _, cx| {
            if has_children {
                toggle_extension_view_item(ws, &click_key, &id, cx);
            } else {
                activate_extension_view(ws, click_key.clone(), Some(id.clone()), cx);
            }
        }));
    CresoWorkspace::attach_indent_guides(element, row.depth, theme.border.opacity(0.65))
        .child(disclosure)
        .child(
            div()
                .min_w(px(0.0))
                .truncate()
                .text_xs()
                .line_height(rems(1.0))
                .child(row.label),
        )
        .children(row.description.map(|description| {
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(description)
        }))
}

/// The model and expansion state of the open tree view, for the sidebar panel.
pub(crate) fn active_extension_tree(
    ws: &CresoWorkspace,
) -> Option<(&ViewKey, &str, Option<&ViewState>)> {
    let views = &ws.extensions.views;
    let key = views.active_tree.as_ref()?;
    if views.panels.contains_key(key) {
        return None;
    }
    let title = views
        .trees
        .iter()
        .find(|button| button.key == *key)
        .map_or(key.view.as_str(), |button| button.title.as_str());
    Some((key, title, views.models.get(key)))
}

pub(crate) fn extension_tree_toggled<'a>(
    ws: &'a CresoWorkspace,
    key: &ViewKey,
) -> Option<&'a HashSet<String>> {
    ws.extensions.views.toggled.get(key)
}
