//! Where extension dialogs appear in the window and where their answers go.
//!
//! Free functions over [`CresoWorkspace`]; the dialog entities live in
//! [`crate::extension_dialogs`]. Unused, this costs one idle task per window waiting on a channel.

use std::sync::Arc;

use creso_extension_api::dialog::{Answer, Dialog, Level, Response};
use creso_extensions::addons::{AddonRuntime, CommandOutcome};
use creso_extensions::editor_api::CommandEffect;
use creso_extensions::session::{Prompt, SessionKey, SessionRegistry};
use gpui_kit::{AppContext as _, Context, Entity, Subscription, Task, Window};

use crate::extension_dialogs::{
    self, Arrival, Close, DialogView, ExtensionToast, Message, Messages, Modal, OpenModal, Origin,
    ProgressList,
};
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;
use crate::workspace::status_bar::ProgressLine;

type WorkspaceCx<'a> = Context<'a, CresoWorkspace>;

/// Per-window routing state: the message channel, progress items and the open toast.
pub(in crate::workspace) struct ExtensionDialogs {
    messages: Messages,
    progress: ProgressList,
    pub(in crate::workspace) toast: Option<(Entity<ExtensionToast>, Subscription)>,
    _receiver: Task<()>,
}

impl ExtensionDialogs {
    /// Connects the window's session registries and starts the idle message loop.
    pub(in crate::workspace) fn new(
        registries: &[Arc<SessionRegistry>],
        window: &Window,
        cx: &WorkspaceCx<'_>,
    ) -> Self {
        let (messages, receiver) = async_channel::unbounded::<Message>();
        for registry in registries {
            registry.on_prompt(extension_dialogs::prompt_sink(registry, messages.clone()));
        }
        let receiver = cx.spawn_in(window, async move |this, cx| {
            while let Ok(message) = receiver.recv().await {
                let handled = this.update_in(cx, |ws, window, cx| {
                    receive(ws, message, window, cx);
                });
                if handled.is_err() {
                    break;
                }
            }
        });
        Self {
            messages,
            progress: ProgressList::default(),
            toast: None,
            _receiver: receiver,
        }
    }
}

fn receive(
    ws: &mut CresoWorkspace,
    message: Message,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    match message {
        Message::Answer { origin, answer } => route_answer(ws, origin, answer, window, cx),
        Message::Prompt {
            registry,
            key,
            prompt,
        } => match prompt {
            Prompt::Dialog { dialog, handle } => {
                let origin = Origin::Session {
                    registry,
                    key,
                    handle,
                };
                show(ws, origin, dialog, window, cx);
            }
            Prompt::Progress(progress) => {
                if ws
                    .extensions
                    .dialogs
                    .progress
                    .update(key, registry, progress)
                {
                    push_progress(ws, cx);
                }
            }
            Prompt::Done { request } => {
                if ws.extensions.dialogs.progress.done(&key, request) {
                    push_progress(ws, cx);
                }
            }
            Prompt::Ended => session_ended(ws, &key, window, cx),
        },
    }
}

/// Shows `dialog` from `origin`: notifications without buttons in the status bar, with buttons
/// as a corner toast, pick lists and forms as the window's modal.
pub(in crate::workspace) fn show(
    ws: &mut CresoWorkspace,
    origin: Origin,
    dialog: Dialog,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let messages = ws.extensions.dialogs.messages.clone();
    if let Dialog::Notification(notification) = &dialog
        && notification.buttons.is_empty()
    {
        match notification.level {
            Level::Info => ws.set_info(notification.text.clone()),
            Level::Warning | Level::Error => ws.set_error(notification.text.clone()),
        }
        cx.notify();
        return;
    }
    if is_busy(ws, origin.extension(), &dialog, cx) {
        let name = extension_name(ws, origin.extension());
        if let Some(token) = dialog.token() {
            let answer = Answer {
                token: token.to_owned(),
                response: Response::Cancelled,
            };
            let _ = messages.try_send(Message::Answer { origin, answer });
        }
        ws.set_info(format!(
            "{name} wanted to show a dialog; close the open one first"
        ));
        cx.notify();
        return;
    }
    // A newer dialog of the same extension replaces its older toast and modal. Dropping them
    // answers them as cancelled.
    ws.extensions.dialogs.toast = None;
    if let Dialog::Notification(notification) = dialog {
        if matches!(ws.modal.active, Some(ActiveModal::ExtensionDialog { .. })) {
            ws.dismiss_modal(window, cx);
        }
        let title = extension_name(ws, origin.extension());
        let toast = cx.new(|_| ExtensionToast::new(origin, title, notification, messages));
        let subscription = cx.subscribe(&toast, |ws, _, _: &Close, cx| {
            ws.extensions.dialogs.toast = None;
            cx.notify();
        });
        ws.extensions.dialogs.toast = Some((toast, subscription));
        cx.notify();
        return;
    }
    let Some(modal) = Modal::from_dialog(dialog) else {
        return;
    };
    let view = cx.new(|cx| DialogView::new(origin, modal, messages, window, cx));
    let subscription = cx.subscribe_in(&view, window, |ws, _, _: &Close, window, cx| {
        ws.dismiss_modal(window, cx);
    });
    // Replacing the modal drops an older dialog of the same extension, which answers it as
    // cancelled.
    ws.present_modal(
        ActiveModal::ExtensionDialog {
            view: view.clone(),
            _subscription: subscription,
        },
        None,
        window,
        cx,
    );
    view.update(cx, |view, cx| view.focus(window, cx));
}

/// Whether another extension's dialog (or, for a modal, an editor dialog) is open.
fn is_busy(ws: &CresoWorkspace, incoming: &str, dialog: &Dialog, cx: &WorkspaceCx<'_>) -> bool {
    let toast = ws
        .extensions
        .dialogs
        .toast
        .as_ref()
        .map(|(toast, _)| toast.read(cx).origin().extension().to_owned());
    if toast.is_some_and(|extension| extension != incoming) {
        return true;
    }
    let modal = match &ws.modal.active {
        Some(ActiveModal::ExtensionDialog { view, .. }) => {
            Some(view.read(cx).origin().extension().to_owned())
        }
        _ => None,
    };
    let open = match (&ws.modal.active, &modal) {
        (None, _) => OpenModal::Nothing,
        (Some(_), Some(extension)) => OpenModal::Extension(extension),
        (Some(_), None) if matches!(dialog, Dialog::Notification(_)) => OpenModal::Nothing,
        (Some(_), None) => OpenModal::Editor,
    };
    extension_dialogs::arrival(open, incoming) == Arrival::Busy
}

fn extension_name(ws: &CresoWorkspace, id: &str) -> String {
    ws.extensions
        .addons
        .find(id)
        .map_or_else(|| id.to_owned(), |addon| addon.manifest.name.clone())
}

fn route_answer(
    ws: &CresoWorkspace,
    origin: Origin,
    answer: Answer,
    window: &Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let (addon_id, command) = match &origin {
        Origin::Session {
            registry,
            key,
            handle,
        } => {
            // A custom editor's dialog answers as input on its document, so the tab updates.
            let answer = match handle {
                Some(handle) => {
                    match crate::workspace::custom_editor::workspace::answer_dialog(
                        ws, key, *handle, answer, cx,
                    ) {
                        Ok(()) => return,
                        Err(answer) => answer,
                    }
                }
                None => answer,
            };
            if let Some(registry) = registry.upgrade()
                && let Err(error) = registry.answer(key, answer)
            {
                tracing::debug!(extension = %key.extension_id, %error, "dialog answer not sent");
            }
            return;
        }
        Origin::Command { addon, command } => (addon.clone(), command.clone()),
    };
    let Some(AddonRuntime::Extension(plugin)) = ws
        .extensions
        .addons
        .find(&addon_id)
        .filter(|addon| addon.enabled)
        .and_then(|addon| addon.runtime.clone())
    else {
        return;
    };
    let generation = ws.addon_generation();
    cx.spawn_in(window, async move |this, cx| {
        let result = cx
            .background_executor()
            .spawn(async move { plugin.answer(&command, answer) })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            if ws.addon_generation() != generation {
                return;
            }
            match result {
                Ok(CommandOutcome::Dialog(dialog)) => show(ws, origin, dialog, window, cx),
                Ok(CommandOutcome::Editor(CommandEffect::Message { text })) => ws.set_info(text),
                Ok(_) => {}
                Err(error) => ws.set_error(crate::user_error::user_message(
                    crate::user_error::ErrorDomain::Extension,
                    error.to_string(),
                )),
            }
            cx.notify();
        });
    })
    .detach();
}

/// Removes the progress, dialog and toast of a session that stopped, without answering them.
fn session_ended(
    ws: &mut CresoWorkspace,
    key: &SessionKey,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    if ws.extensions.dialogs.progress.ended(key) {
        push_progress(ws, cx);
    }
    if let Some(ActiveModal::ExtensionDialog { view, .. }) = &ws.modal.active
        && view.read(cx).origin().is_session(key)
    {
        view.update(cx, |view, _| view.forget());
        ws.dismiss_modal(window, cx);
    }
    let toast_ended = ws
        .extensions
        .dialogs
        .toast
        .as_ref()
        .is_some_and(|(toast, _)| toast.read(cx).origin().is_session(key));
    if toast_ended {
        if let Some((toast, _)) = ws.extensions.dialogs.toast.take() {
            toast.update(cx, |toast, _| toast.forget());
        }
        cx.notify();
    }
}

/// Hands the progress lines to the status bar; only the status bar is notified.
fn push_progress(ws: &CresoWorkspace, cx: &mut WorkspaceCx<'_>) {
    let lines = ws
        .extensions
        .dialogs
        .progress
        .items()
        .iter()
        .map(|item| ProgressLine::new(&item.key, &item.progress))
        .collect();
    ws.status
        .view
        .update(cx, |bar, cx| bar.set_extension_progress(lines, cx));
}

/// The cancel button of the progress item of `request` in session `key`.
pub(in crate::workspace) fn cancel_progress(ws: &CresoWorkspace, key: &SessionKey, request: u64) {
    if let Some(registry) = ws.extensions.dialogs.progress.cancel_target(key, request) {
        registry.cancel_request(key, request);
    }
}
