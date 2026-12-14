//! Dialogs and progress that a session extension shows while it works.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use creso_extension_api::dialog::Dialog;

use super::SessionKey;

/// Shortest time between two shown progress updates of one request. The SDK sends at most 10
/// per second; the slack keeps updates that arrive a little early.
pub const PROGRESS_INTERVAL: Duration = Duration::from_millis(80);

/// Something a session asks the host to show.
#[derive(Debug, Clone, PartialEq)]
pub enum Prompt {
    /// A pick list, form or notification. Already validated.
    Dialog {
        /// The dialog.
        dialog: Dialog,
        /// The custom editor document it belongs to: its answer goes to that document as
        /// editor input instead of to the session.
        handle: Option<creso_extension_api::session::Handle>,
    },
    /// Progress of a running request. At most one update per [`PROGRESS_INTERVAL`].
    Progress(Progress),
    /// The request that reported progress was answered, failed or cancelled.
    Done {
        /// Request id within the session.
        request: u64,
    },
    /// The session stopped; every progress item and dialog of it is over.
    Ended,
}

/// Progress of one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    /// Request id within the session; cancel it with
    /// [`super::SessionRegistry::cancel_request`].
    pub request: u64,
    /// What runs, for example `Indexing notes`.
    pub title: String,
    /// Completion from 0 to 100, or `None` when unknown.
    pub percent: Option<u8>,
    /// Whether the host shows a cancel button.
    pub cancellable: bool,
}

/// Receives the prompts of every session of a registry, with the session's key. Runs on the
/// session's reader thread, so it must return quickly.
#[derive(Clone)]
pub struct PromptSink(Arc<ShowPrompt>);

type ShowPrompt = dyn Fn(&SessionKey, Prompt) + Send + Sync;

impl PromptSink {
    /// Wraps `show`.
    pub fn new(show: impl Fn(&SessionKey, Prompt) + Send + Sync + 'static) -> Self {
        Self(Arc::new(show))
    }
}

impl std::fmt::Debug for PromptSink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("PromptSink")
    }
}

/// Where one session's prompts go, and when each request last showed progress.
#[derive(Debug, Default)]
pub(super) struct Prompts {
    sink: Option<(SessionKey, PromptSink)>,
    shown: HashMap<u64, Instant>,
}

impl Prompts {
    pub(super) fn connect(&mut self, key: SessionKey, sink: PromptSink) {
        self.sink = Some((key, sink));
    }

    /// The prompt to show now, if any, with where to send it. Progress for a request that is
    /// not waiting, or sooner than [`PROGRESS_INTERVAL`] after the last one, is dropped.
    pub(super) fn accept(
        &mut self,
        prompt: Prompt,
        waiting: impl Fn(u64) -> bool,
        now: Instant,
    ) -> Option<(SessionKey, PromptSink, Prompt)> {
        match &prompt {
            Prompt::Progress(progress) => {
                if !waiting(progress.request) {
                    return None;
                }
                let last = self.shown.get(&progress.request);
                if last.is_some_and(|last| now.duration_since(*last) < PROGRESS_INTERVAL) {
                    return None;
                }
                self.shown.insert(progress.request, now);
            }
            Prompt::Done { request } => {
                self.shown.remove(request)?;
            }
            Prompt::Ended => self.shown.clear(),
            Prompt::Dialog { .. } => {}
        }
        let (key, sink) = self.sink.as_ref()?;
        Some((key.clone(), sink.clone(), prompt))
    }
}

/// Calls the sink outside every session lock.
pub(super) fn show(target: Option<(SessionKey, PromptSink, Prompt)>) {
    if let Some((key, sink, prompt)) = target {
        (sink.0)(&key, prompt);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn progress(request: u64) -> Prompt {
        Prompt::Progress(Progress {
            request,
            title: "Indexing".into(),
            percent: None,
            cancellable: true,
        })
    }

    fn shown(prompts: &mut Prompts, prompt: Prompt, now: Instant) -> bool {
        prompts.accept(prompt, |id| id < 10, now).is_some()
    }

    #[test]
    fn progress_is_rate_limited_and_ends_once() {
        let mut prompts = Prompts::default();
        let key = SessionKey {
            window: 1,
            extension_id: "x".into(),
            purpose: "documents".into(),
        };
        let start = Instant::now();
        // Nothing is shown before a sink is connected, but the rate limit still counts.
        assert!(!shown(&mut prompts, progress(1), start));
        prompts.connect(key, PromptSink::new(|_, _| {}));
        assert!(!shown(
            &mut prompts,
            progress(1),
            start + Duration::from_millis(50)
        ));
        assert!(shown(&mut prompts, progress(1), start + PROGRESS_INTERVAL));
        assert!(shown(&mut prompts, progress(2), start + PROGRESS_INTERVAL));
        assert!(!shown(&mut prompts, progress(11), start), "not waiting");
        assert!(shown(&mut prompts, Prompt::Done { request: 1 }, start));
        assert!(!shown(&mut prompts, Prompt::Done { request: 1 }, start));
        assert!(!shown(&mut prompts, Prompt::Done { request: 3 }, start));
        assert!(shown(&mut prompts, Prompt::Ended, start));
        assert!(!shown(&mut prompts, Prompt::Done { request: 2 }, start));
    }
}
