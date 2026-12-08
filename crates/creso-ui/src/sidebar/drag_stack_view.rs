//! The stack of cards that follows the cursor while Explorer entries are dragged.
//!
//! The view is created when the drag starts, from the Explorer model of that moment, and owns
//! its slide-in animation; nothing in the Explorer runs or re-renders for it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use creso_core::LanguageId;
use creso_projects::FlatTreeRow;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Context, Div, IntoElement, ParentElement,
    Pixels, Point, Render, SharedString, Styled, Window, div, ease_out_quint, px, rems,
};

use super::depth_indent_rems;
use super::drag_stack::{
    CardPlacement, CardSource, DragOrigin, Offset, badge_text, place_cards, stack_entries,
};
use super::explorer_model::ExplorerModel;
use super::indent::TREE_ROW_HEIGHT_REMS;
use crate::file_icon_view::FileIcons;

/// How long the cards take to slide from their rows into the stack.
const SLIDE_IN: Duration = Duration::from_millis(200);
/// Card width in `rem`.
const CARD_WIDTH_REMS: f32 = 13.0;
/// Card padding left of the icon in `rem` (`px_2`).
const CARD_PADDING_REMS: f32 = 0.5;
/// Explorer rows draw a 1 px border around their content.
const BORDER_PX: f32 = 1.0;
const ICON_SIZE: f32 = 15.0;

/// What a card's icon is drawn from.
enum CardIcon {
    /// The entry's Explorer row, so the icon matches the tree.
    Row(Box<FlatTreeRow>),
    /// A folder inside a compacted row (`a/b/c`).
    Folder,
    /// An entry without a row; drawn as a file.
    File,
}

struct DragCard {
    name: SharedString,
    path: PathBuf,
    icon: CardIcon,
    placement: CardPlacement,
}

/// Drag preview for files and folders dragged out of the Explorer.
pub(crate) struct SidebarDragStackView {
    /// Top card first.
    cards: Vec<DragCard>,
    badge: Option<SharedString>,
    /// `None` only for the stack built without the Explorer model, which draws no icons.
    icons: Option<FileIcons>,
    animate: bool,
}

/// The drag as the sidebar knows it when it starts.
pub(crate) struct DragStart<'a> {
    pub(crate) paths: &'a [PathBuf],
    pub(crate) grabbed: &'a Path,
    pub(crate) grabbed_row: usize,
    /// The cursor relative to the grabbed row's top-left corner.
    pub(crate) cursor_offset: Point<Pixels>,
}

impl SidebarDragStackView {
    pub(crate) fn new(model: &ExplorerModel, drag: &DragStart<'_>, window: &Window) -> Self {
        let rem = window.rem_size();
        let row_height = f32::from(rems(TREE_ROW_HEIGHT_REMS).to_pixels(rem));
        let viewport = model.scroll.0.borrow().base_handle.bounds();
        let origin = DragOrigin {
            grabbed_row: drag.grabbed_row,
            grabbed_top: f32::from(window.mouse_position().y - drag.cursor_offset.y),
            row_height,
            viewport_top: f32::from(viewport.top()),
            viewport_bottom: f32::from(viewport.bottom()),
        };
        let rows = model.rows();
        let entries: Vec<(&PathBuf, Option<(usize, &FlatTreeRow)>)> =
            stack_entries(drag.paths, drag.grabbed)
                .into_iter()
                .filter_map(|index| drag.paths.get(index))
                .map(|path| (path, find_row(rows, path)))
                .collect();
        let sources: Vec<CardSource> = entries
            .iter()
            .map(|(_, row)| CardSource {
                row: row.map(|(index, _)| index),
                content_x: row.map_or(0.0, |(_, row)| {
                    BORDER_PX + f32::from(depth_indent_rems(row.depth).to_pixels(rem))
                }),
            })
            .collect();
        let cursor = Offset::new(
            f32::from(drag.cursor_offset.x),
            f32::from(drag.cursor_offset.y),
        );
        let card_inset = BORDER_PX + f32::from(rems(CARD_PADDING_REMS).to_pixels(rem));
        let placements = place_cards(&origin, cursor, row_height, card_inset, &sources);
        let cards = entries
            .into_iter()
            .zip(placements)
            .map(|((path, row), placement)| DragCard {
                name: entry_name(path).into(),
                path: path.clone(),
                icon: match row {
                    Some((_, row)) if row.path == *path => CardIcon::Row(Box::new(row.clone())),
                    Some(_) => CardIcon::Folder,
                    None => CardIcon::File,
                },
                placement,
            })
            .collect();
        Self {
            cards,
            badge: badge_text(drag.paths.len()).map(SharedString::from),
            icons: Some(model.icons.clone()),
            animate: model.animate_drags,
        }
    }

    /// The stack already in place under the cursor, with names only. Used when the Explorer
    /// model is gone by the time the drag starts.
    pub(crate) fn without_model(drag: &DragStart<'_>) -> Self {
        let cursor = Offset::new(
            f32::from(drag.cursor_offset.x),
            f32::from(drag.cursor_offset.y),
        );
        let entries: Vec<&PathBuf> = stack_entries(drag.paths, drag.grabbed)
            .into_iter()
            .filter_map(|index| drag.paths.get(index))
            .collect();
        let sources = vec![
            CardSource {
                row: None,
                content_x: 0.0
            };
            entries.len()
        ];
        let origin = DragOrigin {
            grabbed_row: drag.grabbed_row,
            grabbed_top: 0.0,
            row_height: 0.0,
            viewport_top: 0.0,
            viewport_bottom: 0.0,
        };
        // Matches the card height at the default rem size.
        let card_height = TREE_ROW_HEIGHT_REMS * 16.0;
        let cards = entries
            .into_iter()
            .zip(place_cards(&origin, cursor, card_height, 0.0, &sources))
            .map(|(path, placement)| DragCard {
                name: entry_name(path).into(),
                path: path.clone(),
                icon: CardIcon::File,
                placement,
            })
            .collect();
        Self {
            cards,
            badge: badge_text(drag.paths.len()).map(SharedString::from),
            icons: None,
            animate: false,
        }
    }

    fn render_icon(&self, card: &DragCard, cx: &App) -> Option<AnyElement> {
        let icons = self.icons.as_ref()?;
        Some(match &card.icon {
            CardIcon::Row(row) => icons.tree(row, cx),
            CardIcon::Folder => icons.folder(&card.path, true, ICON_SIZE, cx),
            CardIcon::File => icons.file(
                Some(&card.path),
                LanguageId::from_path(&card.path),
                ICON_SIZE,
                cx,
            ),
        })
    }

    fn render_card(&self, depth: usize, card: &DragCard, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let element = div()
            .absolute()
            .w(rems(CARD_WIDTH_REMS))
            .h(rems(TREE_ROW_HEIGHT_REMS))
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .px_2()
            .rounded_md()
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .shadow_md()
            .text_xs()
            .text_color(theme.popover_foreground)
            .children(self.render_icon(card, cx))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .child(card.name.clone()),
            );
        self.place(element, ("sidebar-drag-card", depth), card.placement)
    }

    /// The count badge, in its own layer over the top card's top-right corner. It is drawn
    /// after every card so no card border or shadow paints over it.
    fn render_badge(&self, cx: &App) -> Option<AnyElement> {
        let badge = self.badge.as_ref()?;
        let top = self.cards.first()?;
        let theme = cx.theme();
        let layer = div()
            .absolute()
            .w(rems(CARD_WIDTH_REMS))
            .h(rems(TREE_ROW_HEIGHT_REMS))
            .child(
                div()
                    .absolute()
                    .top(px(-7.0))
                    .right(px(-7.0))
                    .px_1p5()
                    .rounded_full()
                    .bg(theme.primary)
                    .text_color(theme.primary_foreground)
                    .text_xs()
                    .shadow_sm()
                    .child(badge.clone()),
            );
        Some(self.place(layer, ("sidebar-drag-badge", 0), top.placement))
    }

    /// Positions `element` at its resting place, sliding it there from its start when animated.
    fn place(
        &self,
        element: Div,
        id: (&'static str, usize),
        placement: CardPlacement,
    ) -> AnyElement {
        let CardPlacement { start, end } = placement;
        if !self.animate || start == end {
            return element.left(px(end.x)).top(px(end.y)).into_any_element();
        }
        element
            .with_animation(
                id,
                Animation::new(SLIDE_IN).with_easing(ease_out_quint()),
                move |element, t| {
                    let at = start.lerp(end, t);
                    element.left(px(at.x)).top(px(at.y))
                },
            )
            .into_any_element()
    }
}

impl Render for SidebarDragStackView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("SidebarDragStackView");
        // Cards behind first, so the top card paints over them.
        let cards: Vec<AnyElement> = self
            .cards
            .iter()
            .enumerate()
            .rev()
            .map(|(depth, card)| self.render_card(depth, card, cx))
            .collect();
        div()
            .relative()
            .children(cards)
            .children(self.render_badge(cx))
    }
}

/// The Explorer row showing `path`: its own row, or a compacted row it is a segment of.
fn find_row<'a>(rows: &'a [FlatTreeRow], path: &Path) -> Option<(usize, &'a FlatTreeRow)> {
    rows.iter().enumerate().find(|(_, row)| {
        row.path == path || row.segments.iter().any(|segment| segment.path == path)
    })
}

fn entry_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}
