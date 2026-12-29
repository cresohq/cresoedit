//! A place an extension provides for the agent of one chat: preparing it, asking for its state,
//! and closing it. Everything here blocks, so it runs in the background.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use creso_agents::chat_store::TargetBinding;
use creso_chats_client::target::TargetInfo;
use creso_chats_client::words::{ChatError, ChatText};
use creso_extension_api::targets::{CAPABILITY, Contribution, Phase, Prepare, Prepared, Status};
use creso_extensions::session::{
    CallOptions, RefreshSink, Session, SessionConfig, SessionKey, SessionProgram, SessionRegistry,
};
use creso_git::client::TargetReview;
use creso_kit::BackgroundExecutor;

/// A place an extension could prepare.
#[derive(Clone)]
pub struct Offer {
    pub target: Contribution,
    pub extension: String,
    pub program: SessionProgram,
    pub registry: Arc<SessionRegistry>,
    pub window: u64,
}

impl std::fmt::Debug for Offer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Offer")
            .field("extension", &self.extension)
            .field("window", &self.window)
            .finish_non_exhaustive()
    }
}

/// A prepared place. Dropping it closes the place.
pub(super) struct Place {
    session: Arc<Session>,
    source: Prepared,
    base: String,
    _stop: Sender<()>,
    /// Closed once the place is closed.
    stopped: Receiver<()>,
}

/// Something happened to a place: ask for its state. Closed when its extension is gone.
pub(super) type Updates = Receiver<()>;

fn error(e: impl std::fmt::Display) -> ChatError {
    ChatError::Message(e.to_string())
}

fn status(session: &Session, review: bool) -> Result<Status, ChatError> {
    let value = session
        .request(
            "status",
            serde_json::json!({"review":review}),
            CallOptions::within(Duration::from_secs(30)),
        )
        .map_err(error)?;
    serde_json::from_value(value).map_err(error)
}

#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn validate_location(source: &Prepared, root: &Path) -> Result<PathBuf, ChatError> {
    let mut location = PathBuf::from(&source.location);
    if source.location.starts_with("ssh://") {
        creso_ssh::registry::resolve(&location).map_err(error)?;
    } else if location.is_absolute() && location.is_dir() {
        location = location.canonicalize().map_err(error)?;
        if location.starts_with(root) || root.starts_with(&location) {
            return Err(ChatError::TargetInsideProject);
        }
    } else {
        return Err(ChatError::TargetInvalid);
    }
    Ok(location)
}

impl Offer {
    fn start(&self) -> Result<Arc<Session>, ChatError> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let nonce = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let key = SessionKey {
            window: self.window,
            extension_id: self.extension.clone(),
            purpose: format!("target.{nonce}"),
        };
        let mut config = SessionConfig::new(key.purpose.clone());
        config.required.push(CAPABILITY.into());
        self.registry
            .acquire(&key, || Session::start(&self.program, &config))
            .map_err(error)
    }

    /// Prepares the place for the chat `chat_id` of the project at `cwd`.
    ///
    /// # Errors
    /// When the repository has no commit or the extension cannot prepare a ready place.
    pub(super) fn prepare(
        self,
        cwd: &Path,
        chat_id: &str,
        executor: &BackgroundExecutor,
    ) -> Result<(TargetInfo, Place, Updates), ChatError> {
        let repo = creso_git::GitRepo::discover(cwd).map_err(error)?;
        let base = repo
            .head_oid()
            .map_err(error)?
            .ok_or(ChatError::TargetNeedsCommit)?;
        let session = self.start()?;
        let (stop, ending) = async_channel::bounded::<()>(1);
        let (done, stopped) = async_channel::bounded::<()>(1);
        let owner = session.clone();
        executor
            .spawn(async move {
                let _ = ending.recv().await;
                if owner.is_running()
                    && let Err(err) = owner.request(
                        "teardown",
                        serde_json::Value::Null,
                        CallOptions::within(Duration::from_secs(5)),
                    )
                {
                    tracing::warn!(%err,"Target teardown failed");
                }
                owner.shutdown();
                drop(done);
            })
            .detach();
        let (send, refresh) = async_channel::bounded(1);
        let disconnect = send.clone();
        session.on_refresh(RefreshSink::new(move |name| {
            if name == "status" {
                let _ = send.try_send(());
            }
        }));
        let handle = session.open_handle().map_err(error)?;
        let ended = handle.watch_end();
        executor
            .spawn(async move {
                let _ = ended.recv().await;
                disconnect.close();
                drop(handle);
            })
            .detach();
        let params = Prepare::new(
            self.target.id.clone(),
            repo.root().to_string_lossy(),
            base.clone(),
            chat_id,
        );
        let value = session
            .request(
                "prepare",
                serde_json::to_value(params).map_err(error)?,
                CallOptions::within(Duration::from_secs(600)),
            )
            .map_err(error)?;
        let source: Prepared = serde_json::from_value(value).map_err(error)?;
        let location = validate_location(&source, repo.root())?;
        let current = status(&session, false)?;
        if current.state != Phase::Ready {
            return Err(ChatError::Message(current.message));
        }
        let info = TargetInfo {
            binding: TargetBinding {
                extension: self.extension,
                id: self.target.id,
                name: self.target.name,
                location,
                base: base.clone(),
            },
            state: current.state,
            message: current.message,
            live: true,
        };
        let place = Place {
            session,
            source,
            base,
            _stop: stop,
            stopped,
        };
        Ok((info, place, refresh))
    }
}

/// Why the changes in a place could not be read.
#[derive(Debug)]
pub(super) enum ReviewError {
    /// The place is not ready.
    Status(Status),
    Git(String),
}

/// What the agent of the chat `chat` changed in its place.
type Review = Result<TargetReview, ReviewError>;

impl Place {
    /// Closes the place. The receiver closes once that is done.
    pub(super) fn close(self) -> Receiver<()> {
        self.stopped
    }

    /// Asks the place for its state.
    pub(super) fn ask_status(&self) -> impl FnOnce() -> Status + Send + use<> {
        let session = Arc::downgrade(&self.session);
        move || {
            let Some(session) = session.upgrade() else {
                return gone();
            };
            status(&session, false)
                .unwrap_or_else(|message| Status::new(Phase::Lost, message.text()))
        }
    }

    /// Reads what the agent of `chat` changed, compared with the project at `cwd`.
    pub(super) fn review(
        &self,
        cwd: PathBuf,
        chat: String,
    ) -> impl FnOnce() -> Review + Send + use<> {
        let session = Arc::clone(&self.session);
        let (base, source) = (self.base.clone(), self.source.clone());
        move || {
            let current = match status(&session, true) {
                Ok(value) => value,
                Err(message) => match status(&session, false) {
                    Ok(value) if value.state == Phase::Ready => {
                        return Err(ReviewError::Git(message.text()));
                    }
                    Ok(value) => value,
                    Err(_) => Status::new(Phase::Lost, message.text()),
                },
            };
            if current.state != Phase::Ready {
                return Err(ReviewError::Status(current));
            }
            creso_git::GitRepo::discover(&cwd)
                .and_then(|repo| repo.review_target(&chat, &base, &source.url, &source.branch))
                .map_err(|e| ReviewError::Git(e.to_string()))
        }
    }
}

/// The state of a place whose extension is gone.
pub(super) fn gone() -> Status {
    Status::new(Phase::Ended, ChatText::TargetDisconnected.text())
}
