//! A chat owns one session lease. A restored binding alone can never launch a CLI.
#[cfg(all(test, unix))]
mod tests;
use super::AgentRegistry;
use creso_agents::{LocalSessionId, chat_store::TargetBinding};
use creso_extension_api::targets::{CAPABILITY, Contribution, Phase, Prepare, Prepared, Status};
use creso_extensions::session::{
    CallOptions, RefreshSink, Session, SessionConfig, SessionKey, SessionProgram, SessionRegistry,
};
use gpui_kit::{App, BackgroundExecutor, BorrowAppContext};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Duration;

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

pub struct Target {
    pub binding: TargetBinding,
    pub status: Status,
    pub review: Option<Arc<creso_git::client::TargetReview>>,
    live: Option<Lease>,
}

impl std::fmt::Debug for Target {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Target")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

struct Lease {
    session: Arc<Session>,
    source: Prepared,
    _stop: async_channel::Sender<()>,
    stopped: async_channel::Receiver<()>,
}

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn status(session: &Session, review: bool) -> Result<Status, String> {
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
fn validate_location(source: &Prepared, root: &Path) -> Result<PathBuf, String> {
    let mut location = PathBuf::from(&source.location);
    if source.location.starts_with("ssh://") {
        creso_ssh::registry::resolve(&location).map_err(error)?;
    } else if location.is_absolute() && location.is_dir() {
        location = location.canonicalize().map_err(error)?;
        if location.starts_with(root) || root.starts_with(&location) {
            return Err("Target must be separate from the local project.".into());
        }
    } else {
        return Err("Invalid target location".into());
    }
    Ok(location)
}

impl Offer {
    fn start(&self) -> Result<Arc<Session>, String> {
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

    /// Prepares an extension-provided target and starts watching its status.
    ///
    /// # Errors
    /// Returns an error if the repository has no usable commit or the extension cannot prepare a ready target.
    pub fn prepare(
        self,
        cwd: &Path,
        chat_id: &str,
        executor: &BackgroundExecutor,
    ) -> Result<(Target, Updates), String> {
        let repo = creso_git::GitRepo::discover(cwd).map_err(error)?;
        let base = repo
            .head_oid()
            .map_err(error)?
            .ok_or("Commit the project before using a target.")?;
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
        let params = Prepare {
            id: self.target.id.clone(),
            repository: repo.root().to_string_lossy().into_owned(),
            base: base.clone(),
            chat_id: chat_id.into(),
        };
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
            return Err(current.message);
        }
        let updates = Updates {
            session: Arc::downgrade(&session),
            refresh,
        };
        Ok((
            Target {
                binding: TargetBinding {
                    extension: self.extension,
                    id: self.target.id,
                    name: self.target.name,
                    location,
                    base,
                },
                status: current,
                review: None,
                live: Some(Lease {
                    session,
                    source,
                    _stop: stop,
                    stopped,
                }),
            },
            updates,
        ))
    }
}

impl Target {
    pub const fn is_live(&self) -> bool {
        self.live.is_some()
    }
    pub fn unavailable(binding: TargetBinding) -> Self {
        Self {
            binding,
            status: Status {
                state: Phase::Ended,
                message: "Target not available".into(),
            },
            live: None,
            review: None,
        }
    }
    pub fn path_root(&self) -> &Path {
        let path = &self.binding.location;
        creso_ssh::RemotePath::parse(path)
            .map_or(path.as_path(), |remote| Path::new(remote.client_path()))
    }
    /// Returns the working directory of the ready target.
    ///
    /// # Errors
    /// Returns an error if the target is unready or its live session has exited.
    pub fn location(&self) -> Result<&Path, String> {
        if self.status.state == Phase::Ready
            && self.live.as_ref().is_some_and(|l| l.session.is_running())
        {
            Ok(&self.binding.location)
        } else {
            Err("Target not available".into())
        }
    }
    pub(super) fn map_attachments(
        &self,
        cwd: &Path,
        attachments: &mut [creso_agents::ContextAttachment],
    ) {
        for item in attachments {
            if let Ok(rel) = item.path.strip_prefix(cwd) {
                item.path = self.path_root().join(rel);
            }
        }
    }
    pub fn fetch(
        &self,
        cwd: PathBuf,
        chat: String,
    ) -> Option<
        impl FnOnce() -> Result<creso_git::client::TargetReview, ReviewError> + Send + 'static,
    > {
        let live = self.live.as_ref()?;
        let session = live.session.clone();
        let base = self.binding.base.clone();
        let source = live.source.clone();
        Some(move || {
            let current = match status(&session, true) {
                Ok(value) => value,
                Err(message) => match status(&session, false) {
                    Ok(value) if value.state == Phase::Ready => {
                        return Err(ReviewError::Git(message));
                    }
                    Ok(value) => value,
                    Err(_) => Status {
                        state: Phase::Lost,
                        message,
                    },
                },
            };
            if current.state != Phase::Ready {
                return Err(ReviewError::Status(current));
            }
            creso_git::GitRepo::discover(&cwd)
                .and_then(|repo| repo.review_target(&chat, &base, &source.url, &source.branch))
                .map_err(|e| ReviewError::Git(e.to_string()))
        })
    }
}

#[derive(Debug)]
pub enum ReviewError {
    Status(Status),
    Git(String),
}
pub struct Updates {
    session: Weak<Session>,
    refresh: async_channel::Receiver<()>,
}

impl std::fmt::Debug for Updates {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Updates").finish_non_exhaustive()
    }
}

impl Updates {
    pub fn watch(self, cwd: PathBuf, chat: String, cx: &App) {
        cx.spawn(async move |cx| {
            loop {
                let next = if self.refresh.recv().await.is_ok()
                    && let Some(session) = self.session.upgrade()
                {
                    cx.background_executor()
                        .spawn(async move { status(&session, false) })
                        .await
                        .unwrap_or_else(|message| Status {
                            state: Phase::Lost,
                            message,
                        })
                } else {
                    Status {
                        state: Phase::Ended,
                        message: "Target disconnected".into(),
                    }
                };
                let ended = next.state == Phase::Ended;
                let active = cx.update(|cx| {
                    let Some(id) = AgentRegistry::find_local_id_by_chat_id(&cwd, &chat, cx) else {
                        return false;
                    };
                    AgentRegistry::target_status(&cwd, id, next, cx)
                });
                if ended || !active {
                    break;
                }
            }
        })
        .detach();
    }
}

impl AgentRegistry {
    pub fn target_status(cwd: &Path, id: LocalSessionId, next: Status, cx: &mut App) -> bool {
        let active = cx.update_global::<Self, _>(|reg, _| {
            let s = reg.workspaces.get_mut(cwd)?.session_mut(id)?;
            let t = s.target.as_mut()?;
            t.live.as_ref()?;
            let stop = next.state != Phase::Ready;
            if next.state == Phase::Ended {
                t.live = None;
            }
            t.status = next;
            if stop {
                s.mark_parked();
                reg.close_hub_session(id);
            }
            Some(())
        });
        if active.is_some() {
            Self::notify_workspace_windows(cwd, cx);
            Self::evict_if_unused(cwd, cx);
        }
        active.is_some()
    }
    pub fn target_shutdown(cx: &App) -> Vec<async_channel::Receiver<()>> {
        cx.try_global::<Self>()
            .into_iter()
            .flat_map(|r| r.workspaces.values())
            .flat_map(|rt| &rt.sessions)
            .filter_map(|s| Some(s.target.as_ref()?.live.as_ref()?.stopped.clone()))
            .collect()
    }
}
