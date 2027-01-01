//! The dialogs that connect, rename, and remove another computer.

use creso_chats_client::computers::{PairError, is_invitation};
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::dialog::DialogFooter;
use creso_kit::component::input::{Input, InputEvent, InputState};
use creso_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _};
use creso_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    Subscription, Window, div, prelude::FluentBuilder as _,
};
use creso_ui_agents::away::{self, AddError};
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;

use super::rows::Way;
use crate::modals::ConfirmDialog;

/// Asks for the address and the one-time code of another computer.
pub(super) fn connect(window: &mut Window, cx: &mut App) {
    open_pairing(None, window, cx);
}

/// Asks for a new one-time code, and for the address in case it changed.
pub(crate) fn pair_again(id: &str, window: &mut Window, cx: &mut App) {
    let mut computers = away::computers(cx).iter();
    let known = computers.find(|computer| computer.id == id);
    let known = known.map(|computer| Known {
        id: computer.id.clone(),
        name: computer.name.clone(),
        // One of Smart Connect has none that anybody could enter.
        address: if computer.address.is_smart() {
            String::new()
        } else {
            computer.address.to_string()
        },
    });
    if known.is_some() {
        open_pairing(known, window, cx);
    }
}

/// A computer of the list that is paired again.
struct Known {
    id: String,
    name: String,
    address: String,
}

fn open_pairing(known: Option<Known>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let title = known.as_ref().map_or_else(
        || String::from(tr!("computers.dialog.connect_title")),
        |known| tr!("computers.dialog.pair_again_title", name = known.name),
    );
    let form = cx.new(|cx| Pairing::new(known, window, cx));
    let shown = form.clone();
    window.open_dialog(cx, move |dialog, window, _| {
        dialog
            .centered()
            .w((window.rem_size() * 28.0).min(window.viewport_size().width * 0.94))
            .overlay_closable(false)
            .title(title.clone())
            // Enter belongs to the fields.
            .on_ok(|_, _, cx| {
                cx.propagate();
                false
            })
            .child(shown.clone())
    });
    form.update(cx, |form, cx| form.focus(window, cx));
}

struct Pairing {
    /// The computer that is paired again.
    known: Option<String>,
    address: Entity<InputState>,
    code: Entity<InputState>,
    connecting: bool,
    error: Option<String>,
    _subscriptions: [Subscription; 2],
}

/// Whether the address field also takes an invitation.
const INVITATIONS: bool = creso_remote::SMART_CONNECT;

impl Pairing {
    fn new(known: Option<Known>, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let address = cx.new(|cx| {
            let input = InputState::new(window, cx).localized_placeholder(
                || tr!("computers.dialog.address_example"),
                window,
                cx,
            );
            match &known {
                Some(known) => input.default_value(known.address.clone()),
                None => input,
            }
        });
        let code = cx.new(|cx| {
            InputState::new(window, cx).localized_placeholder(
                || tr!("computers.dialog.code_example"),
                window,
                cx,
            )
        });
        let enters = |input: &Entity<InputState>, cx: &mut Context<'_, Self>| {
            cx.subscribe_in(input, window, |form, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    form.submit(window, cx);
                }
            })
        };
        let subscriptions = [enters(&address, cx), enters(&code, cx)];
        Self {
            known: known.map(|known| known.id),
            address,
            code,
            connecting: false,
            error: None,
            _subscriptions: subscriptions,
        }
    }

    /// Puts the cursor where something is missing.
    fn focus(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let first = if self.known.is_some() && !self.address.read(cx).value().is_empty() {
            &self.code
        } else {
            &self.address
        };
        first.update(cx, |input, cx| input.focus(window, cx));
    }

    fn submit(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        if self.connecting {
            return;
        }
        self.connecting = true;
        self.error = None;
        cx.notify();
        let address = self.address.read(cx).value().to_string();
        let code = self.code.read(cx).value().to_string();
        let form = cx.weak_entity();
        let window = window.window_handle();
        away::add(
            self.known.as_deref(),
            &address,
            &code,
            cx,
            move |added, cx| {
                // The dialog, or its window, may be closed by now.
                let _ = window.update(cx, |_, window, cx| {
                    let _ = form.update(cx, |form, cx| {
                        form.connecting = false;
                        match added {
                            Ok(()) => window.close_dialog(cx),
                            Err(error) => form.error = Some(error_text(&error)),
                        }
                        cx.notify();
                    });
                });
            },
        );
    }
}

/// Why pairing did not work, and what helps.
fn error_text(error: &AddError) -> String {
    let text = match error {
        AddError::Address => tr!("computers.dialog.wrong_address"),
        AddError::Pairing(PairError::WrongCode) => tr!("computers.dialog.wrong_code"),
        AddError::Pairing(PairError::Damaged) => tr!("computers.dialog.damaged_invitation"),
        AddError::SmartOff => tr!("computers.dialog.smart_off"),
        AddError::Pairing(PairError::TooOften) => tr!("computers.dialog.too_often"),
        AddError::Pairing(PairError::NoCresoEdit) => tr!("computers.dialog.no_cresoedit"),
        AddError::Pairing(PairError::NotReachable(reason)) => {
            return format!("{} ({reason})", tr!("computers.dialog.unreachable"));
        }
        AddError::ListBroken => {
            let error = tr!("computers.dialog.list_broken");
            return tr!("computers.dialog.not_saved", error);
        }
        AddError::NotSaved(error) => return tr!("computers.dialog.not_saved", error),
    };
    text.into()
}

impl Render for Pairing {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("Pairing");
        let theme = cx.theme();
        let field = |label: &'static str, input: &Entity<InputState>| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_sm().child(label))
                .child(
                    Input::new(input)
                        .aria_label(label)
                        .disabled(self.connecting),
                )
        };
        let is_filled = !self.address.read(cx).value().trim().is_empty();
        let is_invitation = is_invitation(&self.address.read(cx).value());
        let address = if INVITATIONS {
            tr!("computers.dialog.address_or_invitation")
        } else {
            tr!("computers.dialog.address")
        };
        let label = if self.connecting {
            tr!("computers.dialog.connecting")
        } else {
            tr!("computers.dialog.connect")
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(tr!("computers.dialog.explain")),
            )
            .when(INVITATIONS, |form| {
                form.child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(tr!("computers.dialog.explain_invitation")),
                )
            })
            .child(field(address, &self.address))
            .when(!is_invitation, |form| {
                form.child(field(tr!("computers.dialog.code"), &self.code))
            })
            .when_some(self.error.clone(), |form, error| {
                form.child(div().text_sm().text_color(theme.danger).child(error))
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel-pairing")
                            .label(tr!("common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("submit-pairing")
                            .primary()
                            .label(label)
                            .loading(self.connecting)
                            .disabled(self.connecting || !is_filled)
                            .on_click(cx.listener(|form, _, window, cx| form.submit(window, cx))),
                    ),
            )
    }
}

pub(super) fn rename(id: &str, name: &str, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let input = cx.new(|cx| InputState::new(window, cx).default_value(name.to_owned()));
    let (field, id) = (input.clone(), id.to_owned());
    let submit = std::rc::Rc::new(move |cx: &mut App| {
        let name = field.read(cx).value().to_string();
        away::rename(&id, &name, cx)
    });
    let field = input.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let (enter, click) = (submit.clone(), submit.clone());
        dialog
            .centered()
            .title(tr!("computers.dialog.rename_title"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr!("computers.dialog.rename_explain")),
                    )
                    .child(Input::new(&field).aria_label(tr!("computers.dialog.name"))),
            )
            .on_ok(move |_, _, cx| enter(cx))
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("cancel-rename-computer")
                            .label(tr!("common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("rename-computer")
                            .primary()
                            .label(tr!("common.rename"))
                            .on_click(move |_, window, cx| {
                                if click(cx) {
                                    window.close_dialog(cx);
                                }
                            }),
                    ),
            )
    });
    input.update(cx, |input, cx| input.focus(window, cx));
}

/// Says how a computer is connected.
pub(super) fn explain_way(way: &Way, window: &mut Window, cx: &mut App) {
    // There is nothing to decide.
    let closed = ConfirmDialog::new("explain-way", way.label.clone())
        .detail(way.explained.clone())
        .primary(tr!("common.close"))
        .open(window, cx);
    cx.spawn(async move |_| {
        let _closed = closed.await;
    })
    .detach();
}

pub(super) fn remove(id: &str, name: &str, window: &mut Window, cx: &mut App) {
    let answer = ConfirmDialog::new(
        "remove-computer",
        tr!("computers.dialog.remove_title", name),
    )
    .detail(tr!("computers.dialog.remove_explain"))
    .secondary(tr!("common.cancel"))
    .danger(tr!("computers.dialog.remove"))
    .open(window, cx);
    let id = id.to_owned();
    cx.spawn(async move |cx| {
        if answer.await == Some(1) {
            cx.update(|cx| away::remove(&id, cx));
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::{AddError, PairError, error_text};

    #[test]
    fn every_refusal_says_what_helps() {
        let unreachable = PairError::NotReachable(String::from("timed out"));
        let texts = [
            AddError::Address,
            AddError::Pairing(PairError::WrongCode),
            AddError::Pairing(PairError::TooOften),
            AddError::Pairing(PairError::Damaged),
            AddError::SmartOff,
            AddError::Pairing(PairError::NoCresoEdit),
            AddError::Pairing(unreachable),
            AddError::ListBroken,
            AddError::NotSaved(String::from("disk full")),
        ]
        .map(|error| error_text(&error));
        assert!(texts.iter().any(|text| text.ends_with("(timed out)")));
        assert!(texts.iter().any(|text| text.ends_with(": disk full")));
        let different: std::collections::BTreeSet<_> = texts.iter().collect();
        assert_eq!(different.len(), texts.len(), "{texts:#?}");
    }
}
