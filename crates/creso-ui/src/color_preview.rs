//! Automatic color-literal previews (and picker) for every open editor buffer.
//!
//! # Layout strategy (host-side, until gpui-kit has space-taking inlays)
//!
//! The color-picker **extension** only scans/formats literals. Chips are drawn
//! by the host. True before-content inlays are not in gpui-kit yet, so we
//! reserve the measured whitespace cell immediately before a quoted (or bare)
//! color — typically the space in `: "#rrggbb"` — and paint the chip inside
//! that cell. Quote and hex stay fully visible; overlap with the color string
//! cannot happen when a slot exists. Without whitespace we fall back to a
//! tight overlay just before the visual start (opening quote or `#`).
//!
//! Clicking opens a centered draft panel; Save writes the buffer, Cancel
//! discards.

mod shift;
mod swatch;

use std::time::Duration;

use creso_core::DocumentId;
use creso_extensions::color_api::ColorMatch;
use gpui_kit::base::HslaSliders;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::color_picker::ColorPickerState;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::slider::Slider;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext as _, AvailableSpace, Context, Entity, Hsla, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Rgba, SharedString, StatefulInteractiveElement,
    Styled, WeakEntity, Window, canvas, div, hsla, linear_color_stop, linear_gradient,
    prelude::FluentBuilder as _, px, size,
};

use crate::actions::EditColorAtCursor;
use crate::modals::{ActiveModal, modal_backdrop};
use crate::workspace::CresoWorkspace;
pub(crate) use shift::shift_color_matches;
use swatch::{byte_channels, color_at_offset, place_swatch};

/// Discrete stops used to paint rainbow / lightness tracks behind HSLA sliders.
const SLIDER_TRACK_STEPS: u8 = 48;

/// Converts a detected literal into a GPUI color.
#[must_use]
pub(crate) fn literal_to_hsla(lit: &ColorMatch) -> Hsla {
    let [red, green, blue, alpha] = lit.rgba;
    Rgba {
        r: f32::from(red) / 255.0,
        g: f32::from(green) / 255.0,
        b: f32::from(blue) / 255.0,
        a: f32::from(alpha) / 255.0,
    }
    .into()
}

fn colors_nearly_equal(a: Hsla, b: Hsla) -> bool {
    const EPS: f32 = 0.02;
    (a.h - b.h).abs() < EPS
        && (a.s - b.s).abs() < EPS
        && (a.l - b.l).abs() < EPS
        && (a.a - b.a).abs() < EPS
}

fn quick_colors(cx: &App) -> [Hsla; 12] {
    let theme = cx.theme();
    [
        theme.red,
        theme.red_light,
        theme.yellow,
        theme.yellow_light,
        theme.green,
        theme.green_light,
        theme.cyan,
        theme.cyan_light,
        theme.blue,
        theme.blue_light,
        theme.magenta,
        hsla(0.0, 0.0, 1.0, 1.0),
    ]
}

fn stepped_track(colors: impl IntoIterator<Item = Hsla>) -> AnyElement {
    div()
        .absolute()
        .left_0()
        .right_0()
        .h(px(10.0))
        .rounded_full()
        .overflow_hidden()
        .flex()
        .flex_row()
        .children(
            colors
                .into_iter()
                .map(|color| div().flex_1().h_full().bg(color)),
        )
        .into_any_element()
}

fn gradient_track(start: Hsla, end: Hsla) -> AnyElement {
    div()
        .absolute()
        .left_0()
        .right_0()
        .h(px(10.0))
        .rounded_full()
        .overflow_hidden()
        .bg(linear_gradient(
            90.0,
            linear_color_stop(start, 0.0),
            linear_color_stop(end, 1.0),
        ))
        .into_any_element()
}

fn track_step_t(ix: u8) -> f32 {
    let denom = f32::from(SLIDER_TRACK_STEPS.saturating_sub(1).max(1));
    f32::from(ix) / denom
}

fn hue_track_colors() -> Vec<Hsla> {
    (0..SLIDER_TRACK_STEPS)
        .map(|ix| hsla(track_step_t(ix), 1.0, 0.5, 1.0))
        .collect()
}

fn lightness_track_colors(hue: f32) -> Vec<Hsla> {
    (0..SLIDER_TRACK_STEPS)
        .map(|ix| hsla(hue, 1.0, track_step_t(ix), 1.0))
        .collect()
}

fn color_slider_row(
    label: &'static str,
    muted: Hsla,
    value_label: String,
    track: AnyElement,
    slider: Slider,
    transparent: Hsla,
) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(px(14.0))
                .flex_shrink_0()
                .text_xs()
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .text_color(muted)
                .child(label),
        )
        .child(
            div()
                .relative()
                .flex()
                .items_center()
                .flex_1()
                .h(px(28.0))
                .child(track)
                .child(slider.flex_1().bg(transparent)),
        )
        .child(
            div()
                .w(px(40.0))
                .flex_shrink_0()
                .text_xs()
                .text_color(muted)
                .text_right()
                .whitespace_nowrap()
                .child(value_label),
        )
        .into_any_element()
}

fn quick_color_chips(
    doc_id: DocumentId,
    picker: &Entity<ColorPickerState>,
    selected: Hsla,
    accent: Hsla,
    cx: &App,
) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap_1p5()
        .children(quick_colors(cx).into_iter().enumerate().map(|(ix, chip)| {
            let picker = picker.clone();
            let chip_key = (doc_id.raw() << 8) | u64::try_from(ix).unwrap_or(0);
            let is_selected = colors_nearly_equal(chip, selected);
            div()
                .id(("color-quick", chip_key))
                .w(px(24.0))
                .h(px(24.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(if is_selected {
                    accent
                } else {
                    chip.opacity(0.55)
                })
                .when(is_selected, Styled::shadow_sm)
                .bg(chip)
                .cursor_pointer()
                .hover(|s| s.opacity(0.88))
                .on_click(move |_, window, cx| {
                    picker.update(cx, |state, cx| {
                        state.update_color(chip, window, cx);
                    });
                })
        }))
        .into_any_element()
}

fn color_picker_actions(workspace: WeakEntity<CresoWorkspace>, doc_id: DocumentId) -> AnyElement {
    let cancel_ws = workspace.clone();
    let save_ws = workspace;
    div()
        .flex()
        .flex_row()
        .justify_end()
        .gap_2()
        .child(
            Button::new(("color-picker-cancel", doc_id.raw()))
                .small()
                .ghost()
                .label("Cancel")
                .on_click(move |_, window, cx| {
                    let _ = cancel_ws.update(cx, |this, cx| {
                        this.dismiss_modal(window, cx);
                    });
                }),
        )
        .child(
            Button::new(("color-picker-save", doc_id.raw()))
                .small()
                .primary()
                .label("Save")
                .on_click(move |_, window, cx| {
                    let _ = save_ws.update(cx, |this, cx| {
                        this.save_color_picker(window, cx);
                    });
                }),
        )
        .into_any_element()
}

fn color_picker_header(
    color: Hsla,
    hex_input: &Entity<InputState>,
    muted: Hsla,
    border: Hsla,
) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2p5()
        .child(
            div()
                .w(px(36.0))
                .h(px(36.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(border)
                .bg(color)
                .flex_shrink_0()
                .shadow_sm(),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .text_color(muted)
                        .flex_shrink_0()
                        .child("Hex"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(hex_input).small()),
                ),
        )
        .into_any_element()
}

fn color_picker_sliders(
    color: Hsla,
    muted: Hsla,
    transparent: Hsla,
    sliders: &HslaSliders,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(color_slider_row(
            "H",
            muted,
            format!("{:.0}°", color.h * 360.0),
            stepped_track(hue_track_colors()),
            Slider::new(sliders.hue()),
            transparent,
        ))
        .child(color_slider_row(
            "S",
            muted,
            format!("{:.0}%", color.s * 100.0),
            gradient_track(
                hsla(color.h, 0.0, color.l, 1.0),
                hsla(color.h, 1.0, color.l, 1.0),
            ),
            Slider::new(sliders.saturation()),
            transparent,
        ))
        .child(color_slider_row(
            "L",
            muted,
            format!("{:.0}%", color.l * 100.0),
            stepped_track(lightness_track_colors(color.h)),
            Slider::new(sliders.lightness()),
            transparent,
        ))
        .child(color_slider_row(
            "A",
            muted,
            format!("{:.0}%", color.a * 100.0),
            gradient_track(
                hsla(color.h, color.s, color.l, 0.0),
                hsla(color.h, color.s, color.l, 1.0),
            ),
            Slider::new(sliders.alpha()),
            transparent,
        ))
        .into_any_element()
}

fn color_picker_panel(
    doc_id: DocumentId,
    picker: &Entity<ColorPickerState>,
    workspace: WeakEntity<CresoWorkspace>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let surface = theme.popover;
    let border = theme.border;
    let fg = theme.popover_foreground;
    let muted = fg.opacity(0.7);
    let accent = theme.accent;
    let transparent = theme.transparent;
    let color = picker
        .read(cx)
        .displayed_color()
        .unwrap_or_else(|| hsla(0.0, 0.0, 0.0, 1.0));
    let hex_input = picker.read(cx).hex_input().clone();
    let sliders = picker.read(cx).sliders().clone();

    div()
        .id(("color-picker-panel", doc_id.raw()))
        .occlude()
        .w(px(300.0))
        .flex()
        .flex_col()
        .gap_3()
        .p_3()
        .rounded_xl()
        .border_1()
        .border_color(border)
        .bg(surface)
        .text_color(fg)
        .shadow_lg()
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .child(color_picker_header(color, &hex_input, muted, border))
        .child(quick_color_chips(doc_id, picker, color, accent, cx))
        .child(color_picker_sliders(color, muted, transparent, &sliders))
        .child(
            div()
                .pt_2()
                .border_t_1()
                .border_color(border.opacity(0.55))
                .child(color_picker_actions(workspace, doc_id)),
        )
        .into_any_element()
}

impl CresoWorkspace {
    pub(crate) fn on_edit_color_at_cursor(
        &mut self,
        _: &EditColorAtCursor,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.modal.active.is_some() {
            return;
        }
        let Some(doc_id) = self.active_focused_doc_id() else {
            return;
        };
        self.open_color_picker_at_cursor(doc_id, window, cx);
    }

    /// Returns `true` when the Color Picker add-on is enabled and allowed for `doc_id`'s path.
    pub(crate) fn color_picker_enabled_for_doc(&self, doc_id: DocumentId) -> bool {
        self.color_picker_enabled()
            && self
                .tabs
                .document(doc_id)
                .is_some_and(|doc| self.config.color_picker_enabled_for_path(doc.path()))
    }

    pub(crate) fn refresh_color_previews(
        &mut self,
        doc_id: DocumentId,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        if let Some(slot) = self.editors.get_mut(&doc_id) {
            slot.color_previews.clear();
        }
        self.rescan_color_previews(doc_id, window, cx);
    }

    /// Rescans after an edit. Swatches already shifted by the edit stay visible meanwhile.
    pub(crate) fn rescan_color_previews(
        &mut self,
        doc_id: DocumentId,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let allowed_for_doc = self.color_picker_enabled_for_doc(doc_id);
        let provider = allowed_for_doc
            .then(|| self.color_provider().cloned())
            .flatten();
        let generation = self.addon_generation();
        let Some(slot) = self.editors.get_mut(&doc_id) else {
            return;
        };
        slot.color_preview_task = None;
        let snapshot = slot.state.read(cx).text().clone();
        let Some(provider) =
            provider.filter(|_| snapshot.len() <= creso_core::MAX_COLOR_PREVIEW_BYTES)
        else {
            slot.color_previews.clear();
            return;
        };
        let state = slot.state.downgrade();
        let revision = slot.revision;
        slot.color_preview_task = Some(cx.spawn_in(window, async move |this, cx| {
            let executor = cx.background_executor();
            executor.timer(Duration::from_millis(80)).await;
            let colors = executor
                .spawn(async move {
                    let mut found = provider.scan_document(&snapshot.to_string())?;
                    found.sort_by_key(|c| c.range.start);
                    Ok::<_, creso_extensions::ExtensionError>(found)
                })
                .await;
            let _ = this.update(cx, |ws, cx| {
                if ws.addon_generation() != generation {
                    return;
                }
                if let Some(slot) = ws.editors.get_mut(&doc_id)
                    && slot.revision == revision
                    && state.upgrade().as_ref() == Some(&slot.state)
                {
                    match colors {
                        Ok(colors) => slot.color_previews = colors,
                        Err(error) => tracing::warn!(%error, "Color scan failed"),
                    }
                    cx.notify();
                }
            });
        }));
    }

    pub(crate) fn refresh_all_color_previews(&mut self, window: &Window, cx: &Context<'_, Self>) {
        let documents: Vec<_> = self.editors.keys().copied().collect();
        for doc_id in documents {
            self.refresh_color_previews(doc_id, window, cx);
        }
    }

    pub(crate) fn open_color_picker_at_cursor(
        &mut self,
        doc_id: DocumentId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.color_picker_enabled_for_doc(doc_id) {
            return;
        }
        let Some(slot) = self.editors.get(&doc_id) else {
            return;
        };
        let editor = slot.state.read(cx);
        let Some(lit) = color_at_offset(&slot.color_previews, editor.cursor()).cloned() else {
            self.set_info("No color under cursor");
            cx.notify();
            return;
        };
        self.open_color_picker_for_literal(doc_id, lit, window, cx);
    }

    pub(crate) fn open_color_picker_for_literal(
        &mut self,
        doc_id: DocumentId,
        lit: ColorMatch,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.color_picker_enabled_for_doc(doc_id) {
            return;
        }
        let Some(slot) = self.editors.get(&doc_id) else {
            return;
        };
        let document_revision = slot.revision;
        let Ok(original_literal) = slot.state.read(cx).text().try_slice(lit.range.clone()) else {
            return;
        };
        let original_literal = original_literal.to_string();
        let initial = literal_to_hsla(&lit);
        let picker = cx.new(|cx| ColorPickerState::new(window, cx).default_value(initial));
        picker.update(cx, |state, cx| {
            state.set_value(initial, window, cx);
        });

        // Draft-only: refresh the modal preview while editing; buffer writes on Save.
        let subscription = cx.observe(&picker, |_, _, cx| {
            cx.notify();
        });

        self.modal.active = Some(ActiveModal::ColorPicker {
            doc_id,
            range: lit.range,
            original_literal,
            document_revision,
            picker,
            _subscription: subscription,
        });
        cx.notify();
    }

    pub(crate) fn save_color_picker(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(ActiveModal::ColorPicker {
            doc_id,
            range,
            original_literal,
            document_revision,
            picker,
            ..
        }) = self.modal.active.as_ref()
        else {
            return;
        };
        let doc_id = *doc_id;
        let revision = *document_revision;
        let range = range.clone();
        let literal = original_literal.clone();
        let color = picker
            .read(cx)
            .displayed_color()
            .or_else(|| picker.read(cx).value());
        let provider = self.color_provider().cloned();
        let Some(slot) = self.editors.get(&doc_id) else {
            self.dismiss_modal(window, cx);
            return;
        };
        let editor = slot.state.downgrade();
        let generation = self.addon_generation();
        self.dismiss_modal(window, cx);
        let (Some(color), Some(provider)) = (color, provider) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { provider.format(&literal, byte_channels(color)) })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.addon_generation() != generation {
                    return;
                }
                let Some(slot) = ws.editors.get(&doc_id).filter(|slot| {
                    slot.revision == revision && editor.upgrade().as_ref() == Some(&slot.state)
                }) else {
                    ws.set_info("The color could not be changed because the document was edited");
                    cx.notify();
                    return;
                };
                match result {
                    Ok(Some(text)) => slot.state.update(cx, |editor, cx| {
                        editor.set_selected_range(range, cx);
                        editor.replace(SharedString::from(text), window, cx);
                    }),
                    Ok(None) => ws.set_info("The add-on could not format this color"),
                    Err(error) => ws.set_error(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Render after the editor has published this frame's text geometry.
    pub(crate) fn render_color_swatches(
        &self,
        doc_id: DocumentId,
        cx: &Context<'_, Self>,
    ) -> Option<AnyElement> {
        if !self.color_picker_enabled_for_doc(doc_id)
            || self.editors.get(&doc_id)?.color_previews.is_empty()
        {
            return None;
        }
        let workspace = cx.weak_entity();
        Some(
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
                    let visible: Vec<_> = crate::editor_urls::visible_editor_slice(
                        editor,
                        &slot.color_previews,
                        |literal| &literal.range,
                    )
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
                                    (doc_id.raw() << 32)
                                        ^ u64::try_from(literal.range.start).unwrap_or(0),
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
                                            slot.revision == revision
                                                && slot.state.entity_id() == editor_id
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
            .into_any_element(),
        )
    }

    pub(crate) fn render_color_picker_modal(
        doc_id: DocumentId,
        picker: &Entity<ColorPickerState>,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let workspace = cx.weak_entity();
        modal_backdrop("color-picker-backdrop", {
            let workspace = workspace.clone();
            move |_, window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.dismiss_modal(window, cx);
                });
            }
        })
        .child(color_picker_panel(doc_id, picker, workspace, cx))
        .into_any_element()
    }

    pub(crate) fn active_color_under_cursor(&self, cx: &App) -> Option<(DocumentId, ColorMatch)> {
        let doc_id = self.active_focused_doc_id()?;
        if !self.color_picker_enabled_for_doc(doc_id) {
            return None;
        }
        let slot = self.editors.get(&doc_id)?;
        let editor = slot.state.read(cx);
        let lit = color_at_offset(&slot.color_previews, editor.cursor())?;
        Some((doc_id, lit.clone()))
    }

    pub(crate) fn render_status_color_chip(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let (doc_id, lit) = self.active_color_under_cursor(cx)?;
        let color = literal_to_hsla(&lit);
        let border = cx.theme().border;
        let hover_surface = cx.theme().secondary_hover;
        Some(
            div()
                .id(("status-color-chip", doc_id.raw()))
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px_1()
                .rounded_sm()
                .cursor_pointer()
                .hover(move |s| s.bg(hover_surface))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_color_picker_at_cursor(doc_id, window, cx);
                }))
                .child(
                    div()
                        .w(px(12.0))
                        .h(px(12.0))
                        .rounded_sm()
                        .border_1()
                        .border_color(border)
                        .bg(color),
                )
                .child(div().text_xs().child({
                    let [red, green, blue, _] = lit.rgba;
                    format!("#{red:02X}{green:02X}{blue:02X}")
                }))
                .into_any_element(),
        )
    }
}
