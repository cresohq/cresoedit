//! The modal pick list or form an extension shows, answered exactly once.

use std::collections::BTreeSet;
use std::fmt;

use creso_extension_api::dialog::{Answer, Dialog, FieldKind, Input, Pick, Response};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, ScrollHandle,
    Subscription, Window,
};

use super::model::{self, Entry, Origin};
use super::{Message, Messages};

/// Asks the workspace to close the modal after the dialog was answered.
#[derive(Debug, Clone, Copy)]
pub struct Close;

/// A dialog that is shown as the window's modal.
#[derive(Debug)]
pub enum Modal {
    Pick(Pick),
    Input(Input),
}

impl Modal {
    /// `None` for notifications, which are not modal, and for dialogs of newer SDK versions,
    /// which this host cannot show.
    pub fn from_dialog(dialog: Dialog) -> Option<Self> {
        match dialog {
            Dialog::Pick(pick) => Some(Self::Pick(pick)),
            Dialog::Input(input) => Some(Self::Input(input)),
            Dialog::Notification(_) => None,
            _ => {
                tracing::warn!("ignored an extension dialog of an unsupported kind");
                None
            }
        }
    }
}

pub(super) enum Control {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
    Checked(bool),
    Choice(Option<usize>),
}

pub(super) struct PickBody {
    pub(super) pick: Pick,
    pub(super) filter: Entity<InputState>,
    pub(super) visible: Vec<usize>,
    pub(super) selected: usize,
    pub(super) checked: BTreeSet<usize>,
    pub(super) scroll: ScrollHandle,
}

pub(super) struct FormBody {
    pub(super) input: Input,
    pub(super) controls: Vec<Control>,
    pub(super) errors: Vec<Option<String>>,
}

pub(super) enum Body {
    Pick(PickBody),
    Form(FormBody),
}

/// Modal entity for a pick list or form. Dropping it unanswered (Escape, a click outside, a
/// newer dialog of the same extension) answers it as cancelled.
pub struct DialogView {
    origin: Origin,
    token: String,
    messages: Messages,
    answered: bool,
    pub(super) body: Body,
    pub(super) focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Close> for DialogView {}

impl fmt::Debug for DialogView {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DialogView")
            .field("origin", &self.origin)
            .field("answered", &self.answered)
            .finish_non_exhaustive()
    }
}

impl Focusable for DialogView {
    fn focus_handle(&self, _cx: &gpui_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Drop for DialogView {
    fn drop(&mut self) {
        if !self.answered {
            self.send(Response::Cancelled);
        }
    }
}

impl DialogView {
    pub fn new(
        origin: Origin,
        dialog: Modal,
        messages: Messages,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let mut subscriptions = Vec::new();
        let (token, body) = match dialog {
            Modal::Pick(pick) => {
                let placeholder = pick.placeholder.clone().unwrap_or_default();
                let filter = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
                subscriptions.push(cx.subscribe_in(&filter, window, Self::on_filter));
                let visible = (0..pick.items.len()).collect();
                (
                    pick.token.clone(),
                    Body::Pick(PickBody {
                        pick,
                        filter,
                        visible,
                        selected: 0,
                        checked: BTreeSet::new(),
                        scroll: ScrollHandle::new(),
                    }),
                )
            }
            Modal::Input(input) => {
                let controls = input
                    .fields
                    .iter()
                    .map(|field| control(field, &mut subscriptions, window, cx))
                    .collect();
                let errors = input
                    .fields
                    .iter()
                    .map(|field| field.error.clone())
                    .collect();
                (
                    input.token.clone(),
                    Body::Form(FormBody {
                        input,
                        controls,
                        errors,
                    }),
                )
            }
        };
        Self {
            origin,
            token,
            messages,
            answered: false,
            body,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    pub const fn origin(&self) -> &Origin {
        &self.origin
    }

    /// Closes without an answer, because the session that asked stopped.
    pub const fn forget(&mut self) {
        self.answered = true;
    }

    /// Focuses the filter or the first text field.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        match &self.body {
            Body::Pick(body) => body.filter.update(cx, |state, cx| state.focus(window, cx)),
            Body::Form(body) => match body.controls.first() {
                Some(Control::Line(state)) => state.update(cx, |state, cx| state.focus(window, cx)),
                Some(Control::Area(state)) => state.update(cx, |state, cx| state.focus(window, cx)),
                _ => self.focus_handle.focus(window, cx),
            },
        }
    }

    fn on_filter(
        &mut self,
        filter: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match event {
            InputEvent::Change => {
                let query = filter.read(cx).value().to_string();
                if let Body::Pick(body) = &mut self.body {
                    body.visible = model::matching_items(&body.pick.items, &query);
                    body.selected = 0;
                    body.scroll.scroll_to_item(0);
                    cx.notify();
                }
            }
            InputEvent::PressEnter { .. } => self.confirm(cx),
            InputEvent::Focus | InputEvent::Blur => {}
        }
    }

    /// Moves the highlighted row (↑/↓).
    pub(crate) fn move_selection(&mut self, delta: isize, cx: &mut Context<'_, Self>) {
        let Body::Pick(body) = &mut self.body else {
            return;
        };
        let last = body
            .visible
            .len()
            .min(super::render::MAX_ROWS)
            .saturating_sub(1);
        let next = body.selected.saturating_add_signed(delta).min(last);
        if next != body.selected {
            body.selected = next;
            body.scroll.scroll_to_item(next);
            cx.notify();
        }
    }

    /// Checks or unchecks the row `row` of a multi-select list.
    pub(super) fn toggle(&mut self, row: usize, cx: &mut Context<'_, Self>) {
        if let Body::Pick(body) = &mut self.body
            && let Some(&index) = body.visible.get(row)
        {
            body.selected = row;
            if !body.checked.remove(&index) {
                body.checked.insert(index);
            }
            cx.notify();
        }
    }

    /// A click on row `row`: picks it, or toggles it in a multi-select list.
    pub(super) fn click_row(&mut self, row: usize, cx: &mut Context<'_, Self>) {
        let multiple = matches!(&self.body, Body::Pick(body) if body.pick.multiple);
        if multiple {
            self.toggle(row, cx);
        } else if let Body::Pick(body) = &mut self.body {
            body.selected = row;
            self.confirm(cx);
        }
    }

    pub(super) fn set_checked(&mut self, field: usize, checked: bool, cx: &mut Context<'_, Self>) {
        if let Body::Form(body) = &mut self.body
            && let Some(Control::Checked(value)) = body.controls.get_mut(field)
        {
            *value = checked;
            cx.notify();
        }
    }

    pub(super) fn choose(&mut self, field: usize, option: usize, cx: &mut Context<'_, Self>) {
        if let Body::Form(body) = &mut self.body
            && let Some(Control::Choice(value)) = body.controls.get_mut(field)
        {
            *value = Some(option);
            cx.notify();
        }
    }

    /// Whether Enter submits the form: it does unless a text field has the focus, so Enter on a
    /// checkbox submits instead of only toggling it.
    pub(super) fn enter_submits_form(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        let Body::Form(body) = &self.body else {
            return false;
        };
        let text_focused = body.controls.iter().any(|control| match control {
            Control::Line(state) => state.read(cx).focus_handle(cx).contains_focused(window, cx),
            Control::Area(state) => state.read(cx).focus_handle(cx).contains_focused(window, cx),
            Control::Checked(_) | Control::Choice(_) => false,
        });
        !text_focused
            && body
                .controls
                .iter()
                .any(|control| matches!(control, Control::Checked(_)))
    }

    /// Enter: sends the picked rows or the form, unless a field is wrong.
    pub(super) fn confirm(&mut self, cx: &mut Context<'_, Self>) {
        let response = match &mut self.body {
            Body::Pick(body) => {
                let indices: Vec<usize> = if body.checked.is_empty() {
                    body.visible
                        .get(body.selected)
                        .copied()
                        .into_iter()
                        .collect()
                } else {
                    body.checked.iter().copied().collect()
                };
                if indices.is_empty() {
                    return;
                }
                let ids = indices
                    .iter()
                    .filter_map(|&index| body.pick.items.get(index))
                    .map(|item| item.id.clone())
                    .collect();
                Response::picked(ids)
            }
            Body::Form(body) => {
                let entries: Vec<Entry> = body
                    .controls
                    .iter()
                    .map(|control| match control {
                        Control::Line(state) => Entry::Text(state.read(cx).value().to_string()),
                        Control::Area(state) => Entry::Text(state.read(cx).value().to_string()),
                        Control::Checked(checked) => Entry::Checked(*checked),
                        Control::Choice(choice) => Entry::Choice(*choice),
                    })
                    .collect();
                match model::submit(&body.input.fields, &entries) {
                    Ok(values) => Response::submitted(values),
                    Err(errors) => {
                        body.errors = errors;
                        cx.notify();
                        return;
                    }
                }
            }
        };
        self.answer(response, cx);
    }

    /// Escape or the Cancel button.
    pub(super) fn cancel(&mut self, cx: &mut Context<'_, Self>) {
        self.answer(Response::Cancelled, cx);
    }

    fn answer(&mut self, response: Response, cx: &mut Context<'_, Self>) {
        if self.answered {
            return;
        }
        self.send(response);
        self.answered = true;
        cx.emit(Close);
    }

    fn send(&self, response: Response) {
        let answer = Answer::new(self.token.clone(), response);
        let _ = self.messages.try_send(Message::Answer {
            origin: self.origin.clone(),
            answer,
        });
    }
}

fn control(
    field: &creso_extension_api::dialog::Field,
    subscriptions: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<'_, DialogView>,
) -> Control {
    let entry = model::initial_entry(field);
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
                        this.confirm(cx);
                    }
                },
            ));
            Control::Line(state)
        }
    }
}
