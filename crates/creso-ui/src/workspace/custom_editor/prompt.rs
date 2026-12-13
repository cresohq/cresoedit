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

/// An open prompt field.
pub(super) struct OpenPrompt {
    /// The tool that opened it.
    pub(super) tool: String,
    keep_open: bool,
    placeholder: SharedString,
    input: Entity<InputState>,
    /// The extension's text next to the field.
    pub(super) message: Option<SharedString>,
    _subscription: Subscription,
}

impl CustomEditorView {
    /// Opens the prompt of the tool that claims `shortcut`. `false` when none does.
    pub(super) fn open_prompt_for(
        &mut self,
        shortcut: Shortcut,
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
        self.open_prompt(&tool, window, cx);
        true
    }

    /// Opens (or focuses) the prompt of tool `id` and selects its text.
    pub(super) fn open_prompt(
        &mut self,
        id: &str,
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
        if self.prompt.as_ref().is_none_or(|open| open.tool != id) {
            let placeholder = SharedString::from(spec.placeholder);
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder.clone()));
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
                tool: id.to_owned(),
                keep_open: spec.keep_open,
                placeholder,
                input,
                message: None,
                _subscription: subscription,
            });
        }
        if let Some(open) = &self.prompt {
            open.input.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        }
        cx.notify();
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
        self.prompt
            .as_ref()
            .is_some_and(|open| open.input.read(cx).focus_handle(cx).is_focused(window))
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
        if open.placeholder.as_ref() != spec.placeholder {
            let placeholder = SharedString::from(spec.placeholder.clone());
            open.placeholder = placeholder.clone();
            open.message = None;
            let input = open.input.clone();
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
                .child(div().w(px(320.0)).child(TextInput::new(&open.input).small()))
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
