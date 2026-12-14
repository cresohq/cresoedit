//! The text field a toolbar button opens under the toolbar (`Tool::prompt`), for example
//! Find or Go to Offset. Enter sends `Input::Submit`; Escape closes it.

use creso_extensions::editors::{Input, Shortcut};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input as TextInput, InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement as _, ParentElement as _, SharedString, Styled as _, Subscription, Window, div, px,
};

use super::view::CustomEditorView;
use gpui_kit::component::input::{Textarea, TextareaState};

enum Field {
    Line(Entity<InputState>),
    Cell(Entity<TextareaState>),
}

/// An open prompt field.
pub(super) struct OpenPrompt {
    /// The tool that opened it.
    pub(super) tool: String,
    target: Option<(creso_extensions::editors::Cell, Option<u64>, u64)>,
    keep_open: bool,
    placeholder: SharedString,
    input: Field,
    pub(super) loading: bool,
    /// The extension's text next to the field.
    pub(super) message: Option<SharedString>,
    _subscription: Subscription,
}

impl CustomEditorView {
    pub(super) fn edit_cell(
        &mut self,
        typed: Option<&str>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        if self.layout.read_only {
            return false;
        }
        self.prompt_for(Shortcut::Edit, typed, window, cx)
    }

    fn edit_target(&self) -> (creso_extensions::editors::Cell, Option<u64>, u64) {
        (
            self.selection.cursor,
            self.text.as_ref().map(|text| text.revision),
            self.cache.revision(),
        )
    }

    /// Opens the prompt of the tool that claims `shortcut`. `false` when none does.
    pub(super) fn open_prompt_for(
        &mut self,
        shortcut: Shortcut,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        self.prompt_for(shortcut, None, window, cx)
    }

    fn prompt_for(
        &mut self,
        shortcut: Shortcut,
        typed: Option<&str>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(tool) = self
            .layout
            .toolbar
            .iter()
            .find(|tool| {
                !tool.disabled
                    && tool.prompt.as_ref().and_then(|prompt| prompt.shortcut) == Some(shortcut)
            })
            .map(|tool| tool.id.clone())
        else {
            return false;
        };
        self.start_prompt(&tool, typed, window, cx);
        true
    }

    /// Opens (or focuses) the prompt of tool `id` and selects its text.
    pub(super) fn open_prompt(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.start_prompt(id, None, window, cx);
    }

    fn start_prompt(
        &mut self,
        id: &str,
        typed: Option<&str>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(spec) = self
            .layout
            .toolbar
            .iter()
            .find(|tool| tool.id == id)
            .and_then(|tool| tool.prompt.clone())
        else {
            return;
        };
        let target = (spec.shortcut == Some(Shortcut::Edit)).then(|| self.edit_target());
        if let Some((cell, ..)) = target
            && !self.cache.current(cell.row)
        {
            cx.emit(super::CustomEditorEvent::Message(
                "The cell is still loading. Please try again.".into(),
            ));
            return;
        }
        if self
            .prompt
            .as_ref()
            .is_none_or(|open| open.tool != id || open.target != target)
        {
            let placeholder = SharedString::from(spec.placeholder);
            if let Some((cell, ..)) = target
                && self.layout.cell_text
            {
                self.start_cell(id, cell, typed, placeholder, window, cx);
                return;
            }
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder.clone()));
            if let Some((cell, ..)) = target
                && let Some(value) = self
                    .cache
                    .row(cell.row)
                    .and_then(|row| row.cells.get(usize::from(cell.column)))
            {
                input.update(cx, |state, cx| {
                    state.set_value(
                        value.edit_text.as_ref().unwrap_or(&value.text).clone(),
                        window,
                        cx,
                    );
                });
            }
            let subscription = cx.subscribe_in(
                &input,
                window,
                |this, input, event: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { shift, .. } = event {
                        let text = input.read(cx).value().to_string();
                        this.submit_prompt(text, *shift, window, cx);
                    }
                },
            );
            self.prompt = Some(OpenPrompt {
                target,
                tool: id.to_owned(),
                keep_open: spec.keep_open,
                placeholder,
                input: Field::Line(input),
                loading: false,
                message: None,
                _subscription: subscription,
            });
        }
        if let Some(OpenPrompt {
            input: Field::Line(input),
            ..
        }) = &self.prompt
        {
            input.update(cx, |input, cx| {
                input.focus(window, cx);
                if let Some(text) = typed {
                    input.set_value(text.to_owned(), window, cx);
                } else {
                    input.select_all(window, cx);
                }
            });
        }
        cx.notify();
    }

    fn start_cell(
        &mut self,
        id: &str,
        cell: creso_extensions::editors::Cell,
        typed: Option<&str>,
        placeholder: SharedString,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(document) = self.document.clone() else {
            return;
        };
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .submit_on_enter(true)
                .placeholder(placeholder.clone())
        });
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { shift: false, .. })
                    && this.prompt.as_ref().is_some_and(|open| !open.loading)
                {
                    let value = input.read(cx).value();
                    if value.len() > creso_extensions::editors::MAX_CELL {
                        cx.emit(super::CustomEditorEvent::Message(
                            "Cell exceeds 1 MiB.".into(),
                        ));
                        return;
                    }
                    this.submit_prompt(value.to_string(), false, window, cx);
                }
            },
        );
        self.prompt = Some(OpenPrompt {
            tool: id.to_owned(),
            target: Some(self.edit_target()),
            keep_open: false,
            placeholder,
            input: Field::Cell(input.clone()),
            loading: typed.is_none(),
            message: typed.is_none().then(|| "Loading…".into()),
            _subscription: subscription,
        });
        input.update(cx, |state, cx| {
            if let Some(value) = typed {
                state.insert(value.to_owned(), window, cx);
            }
            state.focus(window, cx);
        });
        cx.notify();
        if typed.is_some() {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { document.cell_text(cell) })
                .await;
            let _ = this.update_in(cx, |view, window, cx| {
                let Some(open) = &mut view.prompt else {
                    return;
                };
                if !matches!(&open.input,Field::Cell(active) if active==&input) {
                    return;
                }
                match result {
                    Ok(value) => {
                        open.loading = false;
                        open.message = None;
                        input.update(cx, |state, cx| {
                            state.set_value(value, window, cx);
                            state.select_all(window, cx);
                        });
                        cx.notify();
                    }
                    Err(error) => {
                        view.close_prompt(window, cx);
                        cx.emit(super::CustomEditorEvent::Message(error.to_string()));
                    }
                }
            });
        })
        .detach();
    }

    fn submit_prompt(
        &mut self,
        text: String,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(open) = &self.prompt else {
            return;
        };
        if open
            .target
            .is_some_and(|target| target != self.edit_target())
        {
            cx.emit(super::CustomEditorEvent::Message(
                "The cell changed. Reopen it before editing.".into(),
            ));
            self.close_prompt(window, cx);
            return;
        }
        let id = open.tool.clone();
        if !open.keep_open {
            self.close_prompt(window, cx);
        }
        self.send(
            Input::Submit {
                id,
                text,
                backwards,
            },
            cx,
        );
    }

    /// Closes the prompt and gives the grid the focus back.
    pub(super) fn close_prompt(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.prompt.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    /// The prompt's field holds the focus.
    pub(crate) fn prompt_focused(&self, window: &Window, cx: &App) -> bool {
        self.prompt.as_ref().is_some_and(|open| match &open.input {
            Field::Line(input) => input.read(cx).focus_handle(cx).is_focused(window),
            Field::Cell(input) => input.read(cx).focus_handle(cx).is_focused(window),
        })
    }

    /// Whether focus is in the tab: the grid or its prompt field.
    pub(crate) fn holds_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx) || self.prompt_focused(window, cx)
    }

    /// The prompt bar, when one is open and its tool still exists.
    pub(super) fn render_prompt(
        &mut self,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> Option<AnyElement> {
        let open = self.prompt.as_mut()?;
        let tool = self
            .layout
            .toolbar
            .iter()
            .find(|tool| tool.id == open.tool && !tool.disabled)?;
        let spec = tool.prompt.as_ref()?;
        open.keep_open = spec.keep_open;
        if open.placeholder.as_ref() != spec.placeholder
            && let Field::Line(input) = &open.input
        {
            let placeholder = SharedString::from(spec.placeholder.clone());
            open.placeholder = placeholder.clone();
            open.message = None;
            let input = input.clone();
            window.defer(cx, move |window, cx| {
                input.update(cx, |input, cx| {
                    input.set_placeholder(placeholder, window, cx);
                });
            });
        }
        let theme = cx.theme();
        let id = self.doc_id.raw();
        let message = open.message.clone().unwrap_or_default();
        Some(
            div()
                .id(("custom-editor-prompt", id))
                .key_context("FileFind")
                // Consume the textarea's propagated submit so the platform
                // cannot insert a trailing newline before PressEnter is handled.
                .on_action(|_: &gpui_kit::component::input::Enter, _, cx| cx.stop_propagation())
                .capture_key_down(cx.listener(|this,event:&gpui_kit::KeyDownEvent,window,cx|{
                    if cfg!(target_os="macos") && event.keystroke.key=="enter" && event.keystroke.modifiers.alt
                        && let Some(OpenPrompt{input:Field::Cell(input),loading:false,..})=&this.prompt{
                        input.update(cx,|state,cx|state.replace("\n",window,cx));
                        cx.stop_propagation();
                    }
                }))
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .p_1()
                .bg(theme.secondary)
                // Escape in the field arrives as the global `DismissModal`.
                .on_action(
                    cx.listener(|this, _: &crate::actions::DismissModal, window, cx| {
                        this.close_prompt(window, cx);
                    }),
                )
                .on_action(
                    cx.listener(|this, _: &crate::actions::CloseFileFind, window, cx| {
                        this.close_prompt(window, cx);
                    }),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tool.label.clone()),
                )
                .child(div().w(px(320.0)).child(match &open.input{
                    Field::Line(input)=>TextInput::new(input).small().into_any_element(),
                    Field::Cell(input)=>Textarea::new(input).disabled(open.loading).into_any_element(),
                }))
                .child(
                    div()
                        .flex_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(message),
                )
                .child(
                    Button::new(("custom-editor-prompt-close", id))
                        .xsmall()
                        .ghost()
                        .label("Close")
                        .on_click(cx.listener(|this, _, window, cx| this.close_prompt(window, cx))),
                )
                .into_any_element(),
        )
    }
}
