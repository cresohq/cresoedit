//! State of the Connect to SSH Host dialog: the form, the login with its prompts, and the offer
//! to install the watch helper.
//!
//! Logging in, resolving the folder, and installing the helper run on the background executor.
//! Prompts of `ssh` (password, passphrase, unknown host key) arrive over a channel and wait for
//! the answer typed here; answers are passed straight to `ssh` and never stored.

use creso_ui_shared::localized_input::LocalizedPlaceholder as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_channel::Sender;
use creso_kit::component::input::{InputEvent, InputState};
use creso_kit::{
    AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Task,
    Window,
};
use creso_ssh::askpass::{AskpassHandler, AskpassRequest, PromptKind};
use creso_ssh::{Connection, SshError};

use super::target::{SshTarget, parse_target};

/// A prompt of `ssh` and where its answer goes (`None` cancels the login).
type PromptReply = Sender<Option<String>>;

/// Requests from the dialog to the workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SshConnectEvent {
    /// Close the dialog without opening anything.
    Cancel,
    /// The user refused the watch helper for this host: remember it.
    HelperDeclined { host: String },
    /// The helper is installed on this host: forget an earlier refusal.
    HelperInstalled { host: String },
    /// Logged in: open the remote project at `root`, then show `notice` if any.
    Opened {
        root: PathBuf,
        notice: Option<String>,
    },
}

/// Where the dialog stands.
pub(super) enum Phase {
    /// Host and folder fields; `error` explains why the last attempt failed.
    Form { error: Option<String> },
    /// `ssh` is logging in.
    Connecting { host: String },
    /// `ssh` asks for a password, passphrase, or host key confirmation.
    Prompt {
        request: AskpassRequest,
        reply: PromptReply,
    },
    /// Logged in; asks whether the watch helper may be installed.
    HelperOffer {
        connection: Arc<Connection>,
        root: PathBuf,
    },
    /// The helper is being installed.
    InstallingHelper { host: String },
}

/// The Connect to SSH Host dialog.
pub(crate) struct SshConnectDialog {
    pub(super) host_input: Entity<InputState>,
    pub(super) folder_input: Entity<InputState>,
    pub(super) secret_input: Entity<InputState>,
    /// Hosts named in the SSH config, read off the UI thread when the dialog opens.
    pub(super) aliases: Vec<String>,
    pub(super) phase: Phase,
    /// Hosts whose helper offer was refused before.
    declined_hosts: Vec<String>,
    /// Set to abort the login in flight (also when the dialog closes).
    cancel: Arc<AtomicBool>,
    /// Focus of the card itself, used while no field is shown.
    pub(super) focus_handle: FocusHandle,
    task: Option<Task<()>>,
    prompt_task: Option<Task<()>>,
    _aliases_task: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SshConnectEvent> for SshConnectDialog {}

impl Focusable for SshConnectDialog {
    fn focus_handle(&self, cx: &creso_kit::App) -> FocusHandle {
        if matches!(self.phase, Phase::Form { .. }) {
            self.host_input.read(cx).focus_handle(cx)
        } else {
            self.focus_handle.clone()
        }
    }
}

impl Drop for SshConnectDialog {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl SshConnectDialog {
    /// Opens the form with the fields filled in from `fields` (host, folder).
    pub(crate) fn new(
        fields: Option<(String, String)>,
        declined_hosts: Vec<String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let (host, folder) = fields.unwrap_or_default();
        let host_input = cx.new(|cx| {
            InputState::new(window, cx)
                .localized_placeholder(
                    || tr!("remote.dialog.host_from_ssh_config_or_user"),
                    window,
                    cx,
                )
                .default_value(host)
        });
        let folder_input = cx.new(|cx| {
            InputState::new(window, cx)
                .localized_placeholder(
                    || tr!("remote.dialog.folder_on_the_host_default_home"),
                    window,
                    cx,
                )
                .default_value(folder)
        });
        let secret_input = cx.new(|cx| InputState::new(window, cx).masked(true));
        let mut subscriptions = Vec::with_capacity(4);
        for input in [&host_input, &folder_input] {
            subscriptions.push(
                cx.subscribe_in(input, window, |dialog, _, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => dialog.connect(window, cx),
                    InputEvent::Change => cx.notify(),
                    InputEvent::Focus | InputEvent::Blur => {}
                }),
            );
        }
        subscriptions.push(cx.subscribe_in(
            &secret_input,
            window,
            |dialog, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    dialog.answer(true, window, cx);
                }
            },
        ));
        let aliases_task = cx.spawn(async move |this, cx| {
            let aliases = cx
                .background_executor()
                .spawn(async {
                    creso_ssh::config::default_config_path()
                        .map_or_default(|path| creso_ssh::config::read_host_aliases(&path))
                })
                .await;
            let _ = this.update(cx, |dialog, cx| {
                dialog.aliases = aliases;
                cx.notify();
            });
        });
        Self {
            host_input,
            folder_input,
            secret_input,
            aliases: Vec::new(),
            phase: Phase::Form { error: None },
            declined_hosts,
            cancel: Arc::new(AtomicBool::new(false)),
            focus_handle: cx.focus_handle(),
            task: None,
            prompt_task: None,
            _aliases_task: aliases_task,
            _subscriptions: subscriptions,
        }
    }

    /// Opens the dialog at the helper offer for a host that is already connected.
    pub(crate) fn offer_helper(
        connection: Arc<Connection>,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let fields = super::target::fields_for_root(&root);
        let mut dialog = Self::new(fields, Vec::new(), window, cx);
        dialog.phase = Phase::HelperOffer { connection, root };
        dialog
    }

    /// Puts `alias` in the Host field.
    pub(super) fn pick_suggestion(
        &self,
        alias: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let alias = alias.to_owned();
        self.host_input
            .update(cx, |input, cx| input.set_value(alias, window, cx));
        self.folder_input
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// Starts the login with the typed host and folder.
    pub(super) fn connect(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        if !matches!(self.phase, Phase::Form { .. }) {
            return;
        }
        let host = self.host_input.read(cx).value();
        let folder = self.folder_input.read(cx).value();
        let target = match parse_target(&host, &folder) {
            Ok(target) => target,
            Err(err) => {
                self.phase = Phase::Form {
                    error: Some(err.message().to_owned()),
                };
                cx.notify();
                return;
            }
        };
        self.start_login(target, window, cx);
    }

    fn start_login(&mut self, target: SshTarget, window: &Window, cx: &mut Context<'_, Self>) {
        self.cancel = Arc::new(AtomicBool::new(false));
        self.phase = Phase::Connecting {
            host: target.host.clone(),
        };
        let (requests, incoming) = async_channel::unbounded::<(AskpassRequest, PromptReply)>();
        let handler_cancel = Arc::clone(&self.cancel);
        let handler: AskpassHandler = Arc::new(move |request| {
            if handler_cancel.load(Ordering::Acquire) {
                return None;
            }
            let (reply, answer) = async_channel::bounded(1);
            requests.send_blocking((request, reply)).ok()?;
            answer.recv_blocking().ok().flatten()
        });
        self.prompt_task = Some(cx.spawn_in(window, async move |this, cx| {
            while let Ok((request, reply)) = incoming.recv().await {
                let shown = this.update_in(cx, |dialog, window, cx| {
                    dialog.show_prompt(request, reply, window, cx);
                });
                if shown.is_err() {
                    break;
                }
            }
        }));
        let cancel = Arc::clone(&self.cancel);
        let SshTarget { host, folder } = target;
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let login_host = host.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let connection = Connection::connect(&login_host, Some(handler), &cancel)?;
                    let dir = creso_ssh::fs::resolve_dir(&*connection, &folder)?;
                    Ok::<_, SshError>((connection, dir))
                })
                .await;
            let _ = this.update_in(cx, |dialog, window, cx| {
                dialog.logged_in(&host, result, window, cx);
            });
        }));
        cx.notify();
    }

    fn show_prompt(
        &mut self,
        request: AskpassRequest,
        reply: PromptReply,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.cancel.load(Ordering::Acquire) {
            let _ = reply.try_send(None);
            return;
        }
        if request.kind == PromptKind::Secret {
            self.secret_input.update(cx, |input, cx| {
                input.set_value("", window, cx);
                input.focus(window, cx);
            });
        }
        self.phase = Phase::Prompt { request, reply };
        cx.notify();
    }

    /// Answers the open prompt: forwards the reply to `ssh`, or cancels the login when the user
    /// cancels a secret prompt.
    pub(super) fn answer(&mut self, accept: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Phase::Prompt { request, reply } = &self.phase else {
            return;
        };
        let action = prompt_action(request.kind, accept, || {
            self.secret_input.read(cx).value().to_string()
        });
        match action {
            PromptAction::CancelLogin => {
                self.cancel(window, cx);
            }
            PromptAction::Reply(answer) => {
                let _ = reply.try_send(answer);
                // Clears the secret from the field right away; `ssh` already has it.
                self.secret_input
                    .update(cx, |input, cx| input.set_value("", window, cx));
                let host = request.host.clone();
                self.phase = Phase::Connecting { host };
                cx.notify();
            }
        }
    }

    fn logged_in(
        &mut self,
        host: &str,
        result: Result<(Arc<Connection>, String), SshError>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.task = None;
        self.prompt_task = None;
        let (connection, dir) = match result {
            Ok(done) => done,
            Err(err) => {
                tracing::warn!(host, %err, "SSH connect failed");
                let error = (!matches!(err, SshError::Cancelled)).then(|| login_error(&err));
                self.phase = Phase::Form { error };
                self.host_input
                    .update(cx, |input, cx| input.focus(window, cx));
                cx.notify();
                return;
            }
        };
        // The agents use the same connection.
        creso_ui_agents::chats::about_changed(cx);
        let root = creso_ssh::encode(host, &dir);
        let info = connection.info();
        if info.helper_installed || self.declined_hosts.iter().any(|declined| declined == host) {
            let notice = (!info.helper_installed).then(|| unwatched_notice(host));
            cx.emit(SshConnectEvent::Opened { root, notice });
            return;
        }
        self.phase = Phase::HelperOffer { connection, root };
        cx.notify();
    }

    /// Installs the helper (`install`) or refuses it, then opens the project.
    pub(super) fn decide_helper(&mut self, install: bool, cx: &mut Context<'_, Self>) {
        let Phase::HelperOffer { connection, root } = &self.phase else {
            return;
        };
        let (connection, root) = (Arc::clone(connection), root.clone());
        let host = connection.host_name().to_owned();
        if !install {
            cx.emit(SshConnectEvent::HelperDeclined { host: host.clone() });
            cx.emit(SshConnectEvent::Opened {
                root,
                notice: Some(unwatched_notice(&host)),
            });
            return;
        }
        self.phase = Phase::InstallingHelper { host: host.clone() };
        cx.notify();
        self.task = Some(cx.spawn(async move |this, cx| {
            let runner = Arc::clone(&connection);
            let result = cx
                .background_executor()
                .spawn(async move { creso_ssh::helper::install(&*runner) })
                .await;
            let notice = match result {
                Ok(()) => {
                    connection.mark_helper_installed();
                    let _ = this.update(cx, |_, cx| {
                        cx.emit(SshConnectEvent::HelperInstalled { host: host.clone() });
                    });
                    None
                }
                Err(err) => {
                    tracing::warn!(host, %err, "Installing the SSH watch helper failed");
                    Some(tr!(
                        "remote.dialog.could_not_install_the_watch_helper",
                        host,
                        err
                    ))
                }
            };
            let _ = this.update(cx, |_, cx| {
                cx.emit(SshConnectEvent::Opened { root, notice });
            });
        }));
    }

    /// Stops the login in flight and returns to the form, or closes the dialog from the form.
    pub(super) fn cancel(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        match &self.phase {
            Phase::Form { .. } | Phase::HelperOffer { .. } | Phase::InstallingHelper { .. } => {
                cx.emit(SshConnectEvent::Cancel);
            }
            Phase::Connecting { .. } | Phase::Prompt { .. } => {
                self.cancel.store(true, Ordering::Release);
                if let Phase::Prompt { reply, .. } = &self.phase {
                    let _ = reply.try_send(None);
                }
                self.secret_input
                    .update(cx, |input, cx| input.set_value("", window, cx));
                // A late result of the cancelled login must not replace a new attempt.
                self.task = None;
                self.prompt_task = None;
                self.phase = Phase::Form { error: None };
                self.host_input
                    .update(cx, |input, cx| input.focus(window, cx));
                cx.notify();
            }
        }
    }
}

/// What clicking a button on an SSH askpass prompt does.
#[derive(Debug, PartialEq, Eq)]
enum PromptAction {
    /// Abort the login in flight so OpenSSH does not re-prompt for more passwords.
    CancelLogin,
    /// Send the answer (or `None` to refuse a confirmation) to `ssh`.
    Reply(Option<String>),
}

fn prompt_action(kind: PromptKind, accept: bool, secret: impl FnOnce() -> String) -> PromptAction {
    match (kind, accept) {
        (PromptKind::Secret, false) => PromptAction::CancelLogin,
        (PromptKind::Secret, true) => PromptAction::Reply(Some(secret())),
        (PromptKind::Confirm, false) => PromptAction::Reply(None),
        (PromptKind::Confirm, true) => PromptAction::Reply(Some("yes".to_owned())),
    }
}

/// The status bar notice after opening a project whose outside changes are not watched.
fn unwatched_notice(host: &str) -> String {
    tr!("remote.dialog.files_changed_outside_cresoedit_on_are", host)
}

/// The message shown in the form after a failed login.
pub(super) fn login_error(err: &SshError) -> String {
    match err {
        SshError::ConnectFailed { detail, .. } => tr!("remote.dialog.could_not_connect", detail),
        SshError::UnsupportedShell { shell, .. } => {
            tr!("remote.dialog.the_login_shell_is_not_supported", shell)
        }
        other => tr!("remote.dialog.could_not_open_the_folder", other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_login_failures() {
        let failed = SshError::ConnectFailed {
            host: "devbox".into(),
            detail: "Permission denied (publickey).".into(),
        };
        assert_eq!(
            login_error(&failed),
            "Could not connect: Permission denied (publickey)."
        );
        let csh = SshError::UnsupportedShell {
            host: "devbox".into(),
            shell: "/bin/tcsh".into(),
        };
        assert!(login_error(&csh).contains("/bin/tcsh"));
        assert!(unwatched_notice("devbox").contains("devbox"));
    }

    #[test]
    fn cancelling_secret_prompt_aborts_login() {
        assert_eq!(
            prompt_action(PromptKind::Secret, false, || "unused".to_owned()),
            PromptAction::CancelLogin
        );
        assert_eq!(
            prompt_action(PromptKind::Secret, true, || "s3cret".to_owned()),
            PromptAction::Reply(Some("s3cret".to_owned()))
        );
        assert_eq!(
            prompt_action(PromptKind::Confirm, false, || "unused".to_owned()),
            PromptAction::Reply(None)
        );
        assert_eq!(
            prompt_action(PromptKind::Confirm, true, || "unused".to_owned()),
            PromptAction::Reply(Some("yes".to_owned()))
        );
    }
}
