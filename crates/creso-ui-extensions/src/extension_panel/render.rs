//! Drawing of the extension panel.

use creso_extensions::ui::panel::{self, Action, Detail, Icon as PanelIcon, Row, Table, Tone};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, Context, Div, Hsla, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px, rems, uniform_list,
};

use super::view::{Control, ExtensionPanel, FormState, PanelState};

const ROW_HEIGHT_REMS: f32 = 1.5;
/// Width of a table column in the detail section; a wider table scrolls sideways.
const TABLE_COLUMN_PX: f32 = 96.0;
/// Height of the detail and form area before it scrolls.
const LOWER_MAX_HEIGHT_PX: f32 = 320.0;

pub(super) const fn icon_name(icon: PanelIcon) -> IconName {
    match icon {
        PanelIcon::Text => IconName::FileText,
        PanelIcon::Folder => IconName::Folder,
        PanelIcon::Package => IconName::Package,
        PanelIcon::Check => IconName::Check,
        PanelIcon::Cross => IconName::CircleX,
        PanelIcon::Info => IconName::Info,
        PanelIcon::Warning => IconName::TriangleAlert,
        PanelIcon::Clock => IconName::Clock,
        PanelIcon::Settings => IconName::Settings,
        PanelIcon::Search => IconName::Search,
        PanelIcon::Refresh => IconName::RefreshCw,
        PanelIcon::Plus => IconName::Plus,
        PanelIcon::Play => IconName::Play,
        PanelIcon::Trash => IconName::Trash,
        PanelIcon::Edit => IconName::Pencil,
        // The file icon, and icons of newer SDK versions.
        _ => IconName::File,
    }
}

fn tone_color(tone: Tone, cx: &Context<'_, ExtensionPanel>) -> Hsla {
    let theme = cx.theme();
    match tone {
        Tone::Muted => theme.muted_foreground,
        Tone::Info => theme.info,
        Tone::Success => theme.success,
        Tone::Warning => theme.warning,
        Tone::Error => theme.danger,
        // The default tone, and tones of newer SDK versions.
        _ => theme.foreground,
    }
}

impl Render for ExtensionPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        creso_ui_shared::render_span!("ExtensionPanel");
        self.apply_model(window, cx);
        let root = div()
            .id("extension-panel")
            .track_focus(&self.focus_handle)
            .flex()
            .flex_col()
            .gap_2()
            .size_full()
            .min_h(px(0.0))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "escape" => {
                        this.escape(window, cx);
                        cx.stop_propagation();
                    }
                    "down" if this.list_has_focus(window, cx) => {
                        this.move_cursor(1, cx);
                        cx.stop_propagation();
                    }
                    "up" if this.list_has_focus(window, cx) => {
                        this.move_cursor(-1, cx);
                        cx.stop_propagation();
                    }
                    "enter" if this.focus_handle.is_focused(window) => {
                        this.pick_cursor(cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }));
        let state = self.state.clone();
        match state {
            PanelState::Loading => root
                .child(self.render_header(&[], cx))
                .child(note(tr!("common.loading"), cx)),
            PanelState::Failed(error) => root
                .child(self.render_header(&[], cx))
                .child(note(&error, cx)),
            PanelState::Ready(model) => {
                let mut root = root.child(self.render_header(&model.actions, cx));
                if model.search.is_some() {
                    root = root.child(Input::new(&self.search));
                }
                root = root.child(self.render_list(model.empty.as_deref(), cx));
                let lower = self.render_lower(model.detail.as_ref(), cx);
                root.children(lower)
            }
        }
    }
}

fn note(text: &str, cx: &Context<'_, ExtensionPanel>) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text.to_owned())
}

impl ExtensionPanel {
    fn render_header(&self, actions: &[Action], cx: &Context<'_, Self>) -> Div {
        let mut header = div().flex().items_center().gap_1().child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_sm()
                .child(self.title.clone()),
        );
        for (index, action) in actions.iter().enumerate() {
            let id = action.id.clone();
            let button = Button::new(("extension-panel-action", index))
                .ghost()
                .xsmall()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.send(panel::PanelEvent::action(id.clone()), cx);
                }));
            header = header.child(match action.icon {
                Some(icon) => button
                    .icon(Icon::new(icon_name(icon)))
                    .tooltip(SharedString::from(action.label.clone())),
                None => button.label(action.label.clone()),
            });
        }
        header
    }

    fn render_list(&mut self, empty: Option<&str>, cx: &Context<'_, Self>) -> Div {
        let total = self.cache.total();
        if total == 0 {
            let text =
                if self.cache.loading() || (!self.query.is_empty() && self.cache.revision() == 0) {
                    tr!("extensions.extension_panel.searching")
                } else if self.query.is_empty() {
                    empty.unwrap_or_else(|| tr!("extensions.shared.nothing_to_show"))
                } else {
                    tr!("extensions.extension_panel.no_matches")
                };
            // A search with no answer yet asks for the first page.
            if !self.query.is_empty() && !self.cache.loading() && self.cache.row(0).is_none() {
                self.fetch(0..1, cx);
            }
            return div().child(note(text, cx));
        }
        div().flex_1().min_h(px(80.0)).child(
            uniform_list(
                "extension-panel-rows",
                total,
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    this.fetch(range.clone(), cx);
                    range.map(|index| this.render_row(index, cx)).collect()
                }),
            )
            .size_full()
            .track_scroll(&self.scroll),
        )
    }

    fn render_row(&self, index: usize, cx: &Context<'_, Self>) -> AnyElement {
        let theme = cx.theme();
        let base = div()
            .id(("extension-panel-row", index))
            .flex()
            .items_center()
            .gap_1p5()
            .h(rems(ROW_HEIGHT_REMS))
            .px_1()
            .rounded_sm();
        let Some(row) = self.cache.row(index) else {
            return base.into_any_element();
        };
        let selected = self.selected_id() == Some(row.id.as_str());
        let accent = theme.sidebar_accent;
        base.text_color(theme.foreground)
            .when_selected(selected || self.cursor == Some(index), accent)
            .hover(move |style| style.bg(accent))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.pick(index, cx)))
            .children(row.icon.map(|icon| {
                Icon::new(icon_name(icon))
                    .xsmall()
                    .text_color(tone_color(row.tone, cx))
            }))
            .child(row_title(row, cx))
            .children(row.subtitle.clone().map(|subtitle| {
                div()
                    .min_w(px(0.0))
                    .truncate()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(subtitle)
            }))
            .into_any_element()
    }

    fn selected_id(&self) -> Option<&str> {
        self.picked.as_deref().or(match &self.state {
            PanelState::Ready(model) => model.selected.as_deref(),
            _ => None,
        })
    }

    /// The detail section and the form, below the list.
    fn render_lower(
        &self,
        detail: Option<&Detail>,
        cx: &Context<'_, Self>,
    ) -> Option<gpui_kit::Stateful<Div>> {
        if detail.is_none() && self.form.is_none() {
            return None;
        }
        let theme = cx.theme();
        let mut lower = div()
            .id("extension-panel-lower")
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_2()
            .pt_2()
            .max_h(px(LOWER_MAX_HEIGHT_PX))
            .overflow_y_scroll()
            .border_t_1()
            .border_color(theme.border);
        if let Some(detail) = detail {
            lower = lower.child(render_detail(detail, cx));
        }
        if let Some(form) = &self.form {
            lower = lower.child(self.render_form(form, cx));
        }
        Some(lower)
    }

    fn render_form(&self, form: &FormState, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let PanelState::Ready(model) = &self.state else {
            return div();
        };
        let Some(spec) = &model.form else {
            return div();
        };
        let mut column = div().flex().flex_col().gap_2();
        if let Some(title) = &spec.title {
            column = column.child(div().text_sm().child(title.clone()));
        }
        for (index, (field, control)) in form.fields.iter().zip(&form.controls).enumerate() {
            let widget: AnyElement = match control {
                Control::Line(state) => Input::new(state).into_any_element(),
                Control::Area(state) => Textarea::new(state).into_any_element(),
                Control::Checked(checked) => Checkbox::new(("extension-panel-check", index))
                    .label(field.label.clone())
                    .checked(*checked)
                    .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                        this.set_checked(index, *checked, cx);
                    }))
                    .into_any_element(),
                Control::Choice(choice) => render_choice(field, index, *choice, cx),
            };
            let mut row = div().flex().flex_col().gap_1();
            if !matches!(control, Control::Checked(_)) {
                row = row.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(field.label.clone()),
                );
            }
            row = row.child(widget);
            if let Some(Some(error)) = form.errors.get(index) {
                row = row.child(
                    div()
                        .text_xs()
                        .text_color(theme.danger)
                        .child(error.clone()),
                );
            }
            column = column.child(row);
        }
        column.child(
            div().flex().justify_end().child(
                Button::new("extension-panel-submit")
                    .small()
                    .primary()
                    .label(spec.submit.clone())
                    .on_click(cx.listener(|this, _, _, cx| this.submit_form(cx))),
            ),
        )
    }
}

trait WhenSelected {
    fn when_selected(self, selected: bool, color: Hsla) -> Self;
}

impl WhenSelected for gpui_kit::Stateful<Div> {
    fn when_selected(self, selected: bool, color: Hsla) -> Self {
        if selected { self.bg(color) } else { self }
    }
}

fn row_title(row: &Row, cx: &Context<'_, ExtensionPanel>) -> Div {
    div()
        .flex_shrink_0()
        .max_w_3_4()
        .truncate()
        .text_xs()
        .text_color(tone_color(row.tone, cx))
        .child(row.title.clone())
}

fn render_detail(detail: &Detail, cx: &Context<'_, ExtensionPanel>) -> Div {
    let theme = cx.theme();
    let mut column = div().flex().flex_col().gap_1();
    if let Some(title) = &detail.title {
        column = column.child(div().text_sm().child(title.clone()));
    }
    if let Some(text) = &detail.text {
        let text = div().text_xs().child(text.clone());
        column = column.child(if detail.mono {
            text.font_family(theme.mono_font_family.clone())
        } else {
            text
        });
    }
    for pair in &detail.rows {
        column = column.child(
            div()
                .flex()
                .gap_2()
                .text_xs()
                .child(
                    div()
                        .flex_shrink_0()
                        .max_w_1_3()
                        .truncate()
                        .text_color(theme.muted_foreground)
                        .child(pair.key.clone()),
                )
                .child(
                    div()
                        .min_w(px(0.0))
                        .text_color(tone_color(pair.tone, cx))
                        .child(pair.value.clone()),
                ),
        );
    }
    if let Some(table) = &detail.table {
        column = column.child(render_table(table, cx));
    }
    column
}

fn render_table(table: &Table, cx: &Context<'_, ExtensionPanel>) -> gpui_kit::Stateful<Div> {
    let theme = cx.theme();
    let cell = |text: &str, muted: bool| {
        let cell = div()
            .w(px(TABLE_COLUMN_PX))
            .flex_shrink_0()
            .truncate()
            .pr_2()
            .child(text.to_owned());
        if muted {
            cell.text_color(theme.muted_foreground)
        } else {
            cell
        }
    };
    let mut grid = div()
        .flex()
        .flex_col()
        .text_xs()
        .font_family(theme.mono_font_family.clone())
        .child(
            div()
                .flex()
                .border_b_1()
                .border_color(theme.border)
                .children(table.columns.iter().map(|title| cell(title, true))),
        );
    for row in &table.rows {
        grid = grid.child(
            div()
                .flex()
                .children(row.iter().map(|text| cell(text, false))),
        );
    }
    div()
        .id("extension-panel-table")
        .overflow_x_scroll()
        .child(grid)
}

fn render_choice(
    field: &creso_extension_api::dialog::Field,
    index: usize,
    choice: Option<usize>,
    cx: &Context<'_, ExtensionPanel>,
) -> AnyElement {
    let creso_extension_api::dialog::FieldKind::Choice { options } = &field.kind else {
        return div().into_any_element();
    };
    let mut row = div().flex().flex_row().flex_wrap().gap_1();
    for (option, label) in options.iter().enumerate() {
        let button = Button::new(("extension-panel-choice", index * 1000 + option))
            .xsmall()
            .label(label.clone())
            .on_click(cx.listener(move |this, _, _, cx| this.choose(index, option, cx)));
        row = row.child(if choice == Some(option) {
            button.primary()
        } else {
            button.ghost()
        });
    }
    row.into_any_element()
}
