//! The form an extension asks the user to fill in, shown in a dialog or in its panel.

use creso_extension_api::dialog::{Field, FieldKind};
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::checkbox::Checkbox;
use creso_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use creso_kit::component::{ActiveTheme, Sizable};
use creso_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, IntoElement, ParentElement, Styled,
    Subscription, Window, div,
};

use crate::extension_dialogs::{Entry, initial_entry};

/// The view a form is part of.
pub(crate) trait FormHost: Sized + 'static {
    /// Element IDs of the form's checkboxes and choice buttons.
    const CHECK_ID: &'static str;
    const CHOICE_ID: &'static str;

    fn form_mut(&mut self) -> Option<&mut Form>;

    /// Enter in a text field.
    fn submit(&mut self, cx: &mut Context<'_, Self>);
}

pub(crate) enum Control {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
    Checked(bool),
    Choice(Option<usize>),
}

pub(crate) struct Form {
    pub(crate) fields: Vec<Field>,
    pub(crate) controls: Vec<Control>,
    pub(crate) errors: Vec<Option<String>>,
}

impl Form {
    /// A form with the values and errors `fields` start with. The text fields report Enter
    /// through `subscriptions`.
    pub(crate) fn new<V: FormHost>(
        fields: Vec<Field>,
        subscriptions: &mut Vec<Subscription>,
        window: &mut Window,
        cx: &mut Context<'_, V>,
    ) -> Self {
        let controls = fields
            .iter()
            .map(|field| control(field, subscriptions, window, cx))
            .collect();
        let errors = fields.iter().map(|field| field.error.clone()).collect();
        Self {
            fields,
            controls,
            errors,
        }
    }

    /// What the user entered, one entry per field.
    pub(crate) fn entries(&self, cx: &App) -> Vec<Entry> {
        self.controls
            .iter()
            .map(|control| match control {
                Control::Line(state) => Entry::Text(state.read(cx).value().to_string()),
                Control::Area(state) => Entry::Text(state.read(cx).value().to_string()),
                Control::Checked(checked) => Entry::Checked(*checked),
                Control::Choice(choice) => Entry::Choice(*choice),
            })
            .collect()
    }

    /// One row per field: label, control, and what is wrong with it.
    pub(crate) fn render_fields<V: FormHost>(&self, cx: &Context<'_, V>) -> Vec<Div> {
        let theme = cx.theme();
        self.fields
            .iter()
            .zip(&self.controls)
            .enumerate()
            .map(|(index, (field, control))| {
                let mut row = div().flex().flex_col().gap_1();
                if !matches!(control, Control::Checked(_)) {
                    row = row.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(field.label.clone()),
                    );
                }
                row = row.child(render_control(field, index, control, cx));
                if let Some(Some(error)) = self.errors.get(index) {
                    row = row.child(
                        div()
                            .text_xs()
                            .text_color(theme.danger)
                            .child(error.clone()),
                    );
                }
                row
            })
            .collect()
    }
}

fn control<V: FormHost>(
    field: &Field,
    subscriptions: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<'_, V>,
) -> Control {
    let entry = initial_entry(field);
    let text = match &entry {
        Entry::Text(text) => text.clone(),
        Entry::Checked(_) | Entry::Choice(_) => String::new(),
    };
    match (&field.kind, entry) {
        (FieldKind::Multiline, _) => Control::Area(cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).auto_grow(3, 8);
            state.set_value(text, window, cx);
            state
        })),
        (FieldKind::Checkbox, Entry::Checked(checked)) => Control::Checked(checked),
        (FieldKind::Choice { .. }, Entry::Choice(choice)) => Control::Choice(choice),
        (kind, _) => {
            let placeholder = match kind {
                FieldKind::Text {
                    placeholder: Some(placeholder),
                } => placeholder.clone(),
                _ => String::new(),
            };
            let state = cx.new(|cx| {
                let mut state = InputState::new(window, cx).placeholder(placeholder);
                state.set_value(text, window, cx);
                state
            });
            subscriptions.push(cx.subscribe_in(
                &state,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.submit(cx);
                    }
                },
            ));
            Control::Line(state)
        }
    }
}

fn render_control<V: FormHost>(
    field: &Field,
    index: usize,
    control: &Control,
    cx: &Context<'_, V>,
) -> AnyElement {
    match control {
        Control::Line(state) => Input::new(state).into_any_element(),
        Control::Area(state) => Textarea::new(state).into_any_element(),
        Control::Checked(checked) => Checkbox::new((V::CHECK_ID, index))
            .label(field.label.clone())
            .checked(*checked)
            .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                set_control(this, index, Control::Checked(*checked), cx);
            }))
            .into_any_element(),
        Control::Choice(choice) => render_choice(field, index, *choice, cx),
    }
}

fn render_choice<V: FormHost>(
    field: &Field,
    index: usize,
    choice: Option<usize>,
    cx: &Context<'_, V>,
) -> AnyElement {
    let FieldKind::Choice { options } = &field.kind else {
        return div().into_any_element();
    };
    let mut row = div().flex().flex_row().flex_wrap().gap_1();
    for (option, label) in options.iter().enumerate() {
        let button = Button::new((V::CHOICE_ID, index * 1000 + option))
            .xsmall()
            .label(label.clone())
            .on_click(cx.listener(move |this, _, _, cx| {
                set_control(this, index, Control::Choice(Some(option)), cx);
            }));
        row = row.child(if choice == Some(option) {
            button.primary()
        } else {
            button.ghost()
        });
    }
    row.into_any_element()
}

/// Sets a checkbox or choice the user clicked.
fn set_control<V: FormHost>(this: &mut V, index: usize, value: Control, cx: &mut Context<'_, V>) {
    if let Some(control) = this
        .form_mut()
        .and_then(|form| form.controls.get_mut(index))
    {
        *control = value;
        cx.notify();
    }
}
