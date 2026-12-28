//! The prompt field of an inline edit: the instruction, progress, notes, and the Accept and
//! Reject buttons. A thin view: the workspace keeps the state and pushes a [`ViewModel`].

use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::input::{Enter, Escape, Input, InputEvent, InputState};
use creso_kit::component::{ActiveTheme as _, IconName, Sizable as _, spinner::Spinner};
use creso_kit::{
    AppContext as _, Context, Entity, EventEmitter, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div,
    px, rems,
};

use crate::actions::shortcut_text;

/// Requests from the prompt field to the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum InlineEditEvent {
    /// `Enter` with this instruction.
    Submit(String),
    /// `Esc`: close the field, stop the request, or reject the proposal.
    Escape,
    Accept,
    Reject,
    /// Stop the running request.
    Cancel,
    /// Close the field.
    Close,
}

/// What the field shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ViewPhase {
    Prompt,
    Working,
    Proposal { added: usize, removed: usize },
}

/// A message at the field: an error, or why a proposal was dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Note {
    pub(crate) text: SharedString,
    pub(crate) error: bool,
}

impl Note {
    pub(crate) fn error(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            error: true,
        }
    }

    pub(crate) fn info(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            error: false,
        }
    }
}

/// Everything the field renders from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ViewModel {
    pub(crate) phase: ViewPhase,
    /// The agent that runs the edit (`Claude`), empty while none is available.
    pub(crate) agent: SharedString,
    pub(crate) note: Option<Note>,
}

pub(crate) struct InlineEditView {
    input: Entity<InputState>,
    model: ViewModel,
    focus_handle: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<InlineEditEvent> for InlineEditView {}

impl InlineEditView {
    pub(crate) fn new(
        placeholder: &'static str,
        model: ViewModel,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subscription =
            cx.subscribe_in(&input, window, |_, input, event: &InputEvent, _, cx| {
                if matches!(
                    event,
                    InputEvent::PressEnter {
                        secondary: false,
                        ..
                    }
                ) {
                    let instruction = input.read(cx).value().to_string();
                    cx.emit(InlineEditEvent::Submit(instruction));
                }
            });
        Self {
            input,
            model,
            focus_handle: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    /// Shows `model`; renders again only when it changed.
    pub(crate) fn set_model(&mut self, model: ViewModel, cx: &mut Context<'_, Self>) {
        if self.model != model {
            self.model = model;
            cx.notify();
        }
    }

    pub(crate) fn focus_input(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn status(&self, cx: &Context<'_, Self>) -> creso_kit::AnyElement {
        let theme = cx.theme();
        let agent = &self.model.agent;
        let line = div()
            .flex()
            .items_center()
            .gap_1p5()
            .min_w(px(0.0))
            .text_xs()
            .text_color(theme.muted_foreground);
        if let Some(note) = &self.model.note {
            let color = if note.error {
                theme.danger
            } else {
                theme.muted_foreground
            };
            return line
                .child(
                    div()
                        .text_color(color)
                        .line_clamp(2)
                        .child(note.text.clone()),
                )
                .into_any_element();
        }
        let text: SharedString = match &self.model.phase {
            ViewPhase::Working => tr!("app.inline_edit.editing_with", agent).into(),
            ViewPhase::Proposal { added, removed } => tr!(
                "app.inline_edit.proposes_lines_to_accept_to_reject",
                agent,
                added,
                removed,
                accept_key = accept_key(),
                shortcut_text = shortcut_text("{key:escape}")
            )
            .into(),
            ViewPhase::Prompt if agent.is_empty() => {
                SharedString::from(tr!("app.inline_edit.enter_to_send_esc_to_close_2"))
            }
            ViewPhase::Prompt => tr!("app.inline_edit.enter_to_send_esc_to_close", agent).into(),
        };
        let line = if self.model.phase == ViewPhase::Working {
            line.child(Spinner::new().xsmall().color(theme.muted_foreground))
        } else {
            line
        };
        line.child(div().truncate().child(text)).into_any_element()
    }

    fn buttons(&self, cx: &Context<'_, Self>) -> creso_kit::Div {
        let escape = shortcut_text("{key:escape}");
        let row = div().flex().items_center().gap_1().flex_shrink_0();
        match self.model.phase {
            ViewPhase::Prompt => row.child(
                Button::new("inline-edit-close")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .tooltip(tr!("app.inline_edit.close", escape))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(InlineEditEvent::Close))),
            ),
            ViewPhase::Working => row.child(
                Button::new("inline-edit-cancel")
                    .outline()
                    .xsmall()
                    .label(tr!("app.inline_edit.cancel", escape))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(InlineEditEvent::Cancel))),
            ),
            // Icons only, like Close above: the row shares a narrow editor with the instruction,
            // and the status line below names both keys.
            ViewPhase::Proposal { .. } => row
                .child(
                    Button::new("inline-edit-accept")
                        .primary()
                        .xsmall()
                        .icon(IconName::Check)
                        .tooltip(tr!("app.inline_edit.accept", accept_key = accept_key()))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(InlineEditEvent::Accept))),
                )
                .child(
                    Button::new("inline-edit-reject")
                        .outline()
                        .xsmall()
                        .icon(IconName::Close)
                        .tooltip(tr!("app.inline_edit.reject", escape))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(InlineEditEvent::Reject))),
                ),
        }
    }
}

/// Label of the Accept key: the editor's secondary Enter (`⌘⏎`, `Ctrl+Enter`).
pub(crate) fn accept_key() -> SharedString {
    if cfg!(target_os = "macos") {
        shortcut_text("{key:cmd-enter}")
    } else {
        shortcut_text("{key:ctrl-enter}")
    }
}

impl Render for InlineEditView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("InlineEditView");
        let theme = cx.theme();
        let proposal = matches!(self.model.phase, ViewPhase::Proposal { .. });
        div()
            .id("inline-edit")
            .key_context("InlineEdit")
            .track_focus(&self.focus_handle)
            .occlude()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .gap_1()
            .px_2()
            .bg(theme.background)
            .border_y_1()
            .border_color(theme.border)
            .capture_action(cx.listener(|_, _: &Escape, _, cx| {
                cx.stop_propagation();
                cx.emit(InlineEditEvent::Escape);
            }))
            .capture_action(cx.listener(move |_, action: &Enter, _, cx| {
                if action.secondary && proposal {
                    cx.stop_propagation();
                    cx.emit(InlineEditEvent::Accept);
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_sm().text_color(theme.primary).child("✦"))
                    .child(
                        div()
                            .flex_1()
                            .min_w(rems(6.0))
                            .child(Input::new(&self.input).small()),
                    )
                    .child(self.buttons(cx)),
            )
            .child(self.status(cx))
    }
}
