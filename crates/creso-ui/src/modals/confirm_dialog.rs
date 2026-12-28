//! Themed in-app confirmation and choice dialogs.
//!
//! CresoEdit never opens OS alert sheets (`Window::prompt`, forbidden by Clippy and `check.sh`).
//! [`ConfirmDialog`] builds one on top of the window's dialog layer instead: it stacks above any
//! open workspace modal, restores focus on close, and costs nothing while closed.
//!
//! [`ConfirmDialog::open`] resolves like `Window::prompt` did, to the index of the clicked choice
//! (in the order the choices were added), but to `None` when the dialog is dismissed by any
//! other path (Escape, the close button, the backdrop, or the window going away).

use std::cell::Cell;
use std::future::Future;
use std::rc::Rc;

use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::dialog::DialogFooter;
use creso_kit::component::{ActiveTheme as _, WindowExt as _, v_flex};
use creso_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};

/// How a footer button is styled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChoiceStyle {
    /// Cancel / Close / Later: outlined, never the emphasized action.
    Secondary,
    /// A non-destructive confirmation.
    Primary,
    /// A destructive confirmation (deletes, discards, overwrites).
    Danger,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ChoiceKind {
    Button(ChoiceStyle),
    /// A selectable row in the body with a description under its label.
    Option {
        description: SharedString,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Choice {
    label: SharedString,
    kind: ChoiceKind,
}

/// A centered in-app dialog with a title, an optional detail text, and choices.
#[derive(Clone, Debug)]
pub(crate) struct ConfirmDialog {
    id: &'static str,
    title: SharedString,
    detail: Option<SharedString>,
    code: Option<SharedString>,
    choices: Vec<Choice>,
}

impl ConfirmDialog {
    /// A dialog titled `title`; `id` keeps the element ids of its buttons unique.
    pub(crate) fn new(id: &'static str, title: impl Into<SharedString>) -> Self {
        Self {
            id,
            title: title.into(),
            detail: None,
            code: None,
            choices: Vec::new(),
        }
    }

    /// Body text. Blank lines separate paragraphs; single line breaks are kept.
    #[must_use]
    pub(crate) fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// A verbatim block (a command, a URL) shown in the monospace font under the detail text.
    #[must_use]
    pub(crate) fn code(mut self, code: impl Into<SharedString>) -> Self {
        self.code = Some(code.into());
        self
    }

    /// Adds an outlined footer button (Cancel, Close, Later).
    #[must_use]
    pub(crate) fn secondary(self, label: impl Into<SharedString>) -> Self {
        self.button(label, ChoiceStyle::Secondary)
    }

    /// Adds a primary footer button for a non-destructive confirmation.
    #[must_use]
    pub(crate) fn primary(self, label: impl Into<SharedString>) -> Self {
        self.button(label, ChoiceStyle::Primary)
    }

    /// Adds a danger footer button for a destructive confirmation.
    #[must_use]
    pub(crate) fn danger(self, label: impl Into<SharedString>) -> Self {
        self.button(label, ChoiceStyle::Danger)
    }

    /// Adds a selectable option row with `description` under its label.
    #[must_use]
    pub(crate) fn option(
        mut self,
        label: impl Into<SharedString>,
        description: impl Into<SharedString>,
    ) -> Self {
        self.choices.push(Choice {
            label: label.into(),
            kind: ChoiceKind::Option {
                description: description.into(),
            },
        });
        self
    }

    fn button(mut self, label: impl Into<SharedString>, style: ChoiceStyle) -> Self {
        self.choices.push(Choice {
            label: label.into(),
            kind: ChoiceKind::Button(style),
        });
        self
    }

    fn has_options(&self) -> bool {
        self.choices
            .iter()
            .any(|choice| matches!(choice.kind, ChoiceKind::Option { .. }))
    }

    /// Opens the dialog above everything else in `window`.
    ///
    /// Resolves to the index of the clicked choice, or `None` when it was dismissed.
    pub(crate) fn open(
        self,
        window: &mut Window,
        cx: &mut App,
    ) -> impl Future<Output = Option<usize>> + use<> {
        let (sender, receiver) = async_channel::bounded(1);
        let reply = Reply::new(sender);
        let spec = Rc::new(self);
        window.open_dialog(cx, move |dialog, window, cx| {
            let width_rem = if spec.has_options() { 30.0 } else { 26.0 };
            let dismissed = reply.clone();
            dialog
                .centered()
                .w((window.rem_size() * width_rem).min(window.viewport_size().width * 0.94))
                .title(spec.title.clone())
                // The dialog binds Enter to its own "OK", which would swallow the key. Pass it on
                // so the focused button or option row answers instead.
                .on_ok(|_, _, cx| {
                    cx.propagate();
                    false
                })
                .on_close(move |_, _, _| dismissed.dismiss())
                .children(spec.detail.as_ref().map(|detail| render_detail(detail, cx)))
                .children(spec.code.as_ref().map(|code| render_code(code, cx)))
                .when_options(spec.has_options(), |dialog| {
                    dialog.child(render_options(&spec, &reply, window, cx))
                })
                .footer(render_footer(&spec, &reply))
        });
        async move { receiver.recv().await.ok() }
    }
}

/// `Dialog::when` without pulling `FluentBuilder` into every caller's scope.
trait WhenOptions: Sized {
    fn when_options(self, condition: bool, then: impl FnOnce(Self) -> Self) -> Self {
        if condition { then(self) } else { self }
    }
}

impl WhenOptions for creso_kit::component::dialog::Dialog {}

/// The single answer of one dialog: the first click wins, a dismissal answers `None`.
#[derive(Clone)]
struct Reply(Rc<Cell<Option<async_channel::Sender<usize>>>>);

impl Reply {
    fn new(sender: async_channel::Sender<usize>) -> Self {
        Self(Rc::new(Cell::new(Some(sender))))
    }

    /// Answers with `index` unless the dialog already answered.
    fn send(&self, index: usize) {
        if let Some(sender) = self.0.take() {
            let _ = sender.try_send(index);
        }
    }

    /// Answers `None`: the waiting side sees the channel close.
    fn dismiss(&self) {
        drop(self.0.take());
    }
}

/// Splits `detail` into paragraphs (blank-line separated) of trimmed, non-empty lines.
fn detail_paragraphs(detail: &str) -> Vec<Vec<&str>> {
    detail
        .split("\n\n")
        .map(|paragraph| {
            paragraph
                .lines()
                .map(str::trim_end)
                .filter(|line| !line.trim().is_empty())
                .collect::<Vec<_>>()
        })
        .filter(|lines| !lines.is_empty())
        .collect()
}

fn render_detail(detail: &str, cx: &App) -> AnyElement {
    v_flex()
        .gap_2()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .children(detail_paragraphs(detail).into_iter().map(|lines| {
            v_flex().children(
                lines
                    .into_iter()
                    .map(|line| div().child(SharedString::from(line.to_owned()))),
            )
        }))
        .into_any_element()
}

fn render_code(code: &SharedString, cx: &App) -> AnyElement {
    div()
        .w_full()
        .px_2()
        .py_1p5()
        .rounded(cx.theme().radius)
        .bg(cx.theme().secondary)
        .font_family(cx.theme().mono_font_family.clone())
        .text_xs()
        .text_color(cx.theme().foreground)
        .child(code.clone())
        .into_any_element()
}

fn render_options(
    spec: &ConfirmDialog,
    reply: &Reply,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mut rows = v_flex().gap_1p5();
    for (index, choice) in spec.choices.iter().enumerate() {
        let ChoiceKind::Option { description } = &choice.kind else {
            continue;
        };
        let focus = window
            .use_keyed_state((spec.id, index), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let focused = focus.is_focused(window);
        let click = reply.clone();
        let key = reply.clone();
        rows = rows.child(
            v_flex()
                .id((spec.id, index))
                .track_focus(&focus)
                .w_full()
                .px_3()
                .py_2()
                .gap_0p5()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(if focused {
                    cx.theme().ring
                } else {
                    cx.theme().border
                })
                .cursor_pointer()
                .hover(|style| style.bg(cx.theme().secondary_hover))
                .on_click(move |_, window, cx| {
                    click.send(index);
                    window.close_dialog(cx);
                })
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        key.send(index);
                        window.close_dialog(cx);
                    }
                })
                .child(
                    div()
                        .text_sm()
                        .font_weight(creso_kit::FontWeight::MEDIUM)
                        .text_color(cx.theme().foreground)
                        .child(choice.label.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(description.clone()),
                ),
        );
    }
    rows.into_any_element()
}

fn render_footer(spec: &ConfirmDialog, reply: &Reply) -> DialogFooter {
    let mut footer = DialogFooter::new();
    for (index, choice) in spec.choices.iter().enumerate() {
        let ChoiceKind::Button(style) = choice.kind else {
            continue;
        };
        let reply = reply.clone();
        let label = choice.label.clone();
        let button = Button::new((spec.id, index))
            .label(choice.label.clone())
            .debug_selector(move || format!("confirm-dialog-{label}"))
            .on_click(move |_, window, cx| {
                reply.send(index);
                window.close_dialog(cx);
            });
        footer = footer.child(match style {
            ChoiceStyle::Secondary => button.outline(),
            ChoiceStyle::Primary => button.primary(),
            ChoiceStyle::Danger => button.danger(),
        });
    }
    footer
}

#[cfg(test)]
mod tests;
