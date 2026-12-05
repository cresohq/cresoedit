//! The layer that paints color swatches over an editor and opens the picker on click.

use creso_core::DocumentId;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, AvailableSpace, InteractiveElement, IntoElement, MouseButton,
    StatefulInteractiveElement, Styled, WeakEntity, canvas, div, px, size,
};

use super::literal_to_hsla;
use super::swatch::place_swatch;
use crate::workspace::CresoWorkspace;

/// Paints a swatch beside each visible color literal of `doc_id`, after the editor has published
/// this frame's text geometry.
pub(super) fn render_swatch_layer(
    workspace: WeakEntity<CresoWorkspace>,
    doc_id: DocumentId,
) -> AnyElement {
    canvas(
        move |bounds, window, cx| {
            let Some(entity) = workspace.upgrade() else {
                return Vec::new();
            };
            let Some(slot) = entity.read(cx).editors.get(&doc_id) else {
                return Vec::new();
            };
            let revision = slot.revision;
            let editor_id = slot.state.entity_id();
            let editor = slot.state.read(cx);
            let viewport = bounds.intersect(&editor.input_bounds());
            let border = cx.theme().border;
            let text = editor.text();
            let visible: Vec<_> =
                crate::editor_urls::visible_editor_slice(editor, &slot.color_previews, |literal| {
                    &literal.range
                })
                .iter()
                .filter_map(|literal| {
                    place_swatch(editor, text, viewport, literal.range.start)
                        .map(|swatch| (swatch, literal.clone()))
                })
                .collect();

            visible
                .into_iter()
                .map(|(swatch, literal)| {
                    let workspace = workspace.clone();
                    let color = literal_to_hsla(&literal);
                    let width = swatch.size.width;
                    let mut element = div()
                        .id((
                            "color-swatch",
                            (doc_id.raw() << 32) ^ u64::try_from(literal.range.start).unwrap_or(0),
                        ))
                        .size(width)
                        .rounded(px(2.0))
                        .border_1()
                        .border_color(border)
                        .bg(color)
                        .cursor_pointer()
                        .block_mouse_except_scroll()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| {
                            let _ = workspace.update(cx, |ws, cx| {
                                if ws.editors.get(&doc_id).is_some_and(|slot| {
                                    slot.revision == revision && slot.state.entity_id() == editor_id
                                }) {
                                    ws.open_color_picker_for_literal(
                                        doc_id,
                                        literal.clone(),
                                        window,
                                        cx,
                                    );
                                }
                            });
                        })
                        .into_any_element();
                    let extent = AvailableSpace::Definite(width);
                    element.layout_as_root(size(extent, extent), window, cx);
                    element.prepaint_at(swatch.origin, window, cx);
                    element
                })
                .collect::<Vec<_>>()
        },
        |_, elements, window, cx| {
            for mut element in elements {
                element.paint(window, cx);
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}
