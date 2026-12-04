//! Counts opt-in render spans off the UI thread in one-second windows.

use std::collections::BTreeMap;
use std::sync::{OnceLock, mpsc};
use std::time::{Duration, Instant};

use tracing::{Subscriber, span};
use tracing_subscriber::{Layer, layer::Context};

#[derive(Default)]
pub(super) struct RenderCounts(OnceLock<mpsc::Sender<&'static str>>);

impl<S: Subscriber> Layer<S> for RenderCounts {
    fn on_new_span(&self, attrs: &span::Attributes<'_>, _: &span::Id, _: Context<'_, S>) {
        let metadata = attrs.metadata();
        if metadata.target() == "creso_render" {
            let sender = self.0.get_or_init(|| {
                let (sender, receiver) = mpsc::channel();
                std::thread::spawn(move || report(&receiver));
                sender
            });
            let _ = sender.send(metadata.name());
        }
    }
}

fn report(receiver: &mpsc::Receiver<&'static str>) {
    while let Ok(first) = receiver.recv() {
        let mut counts = BTreeMap::from([(first, 1_u64)]);
        let deadline = Instant::now() + Duration::from_secs(1);
        while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
            let Ok(name) = receiver.recv_timeout(remaining) else {
                break;
            };
            *counts.entry(name).or_default() += 1;
        }
        tracing::info!(target: "creso_render", ?counts, "renders in one second");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::prelude::*;

    #[test]
    fn counts_each_render_once_and_ignores_other_targets() {
        let (sender, receiver) = mpsc::channel();
        let subscriber = tracing_subscriber::registry().with(RenderCounts(OnceLock::from(sender)));
        tracing::subscriber::with_default(subscriber, || {
            let span = tracing::trace_span!(target: "creso_render", "pane");
            span.in_scope(|| {});
            span.in_scope(|| {});
            let _other = tracing::trace_span!("background");
            let _second = tracing::trace_span!(target: "creso_render", "pane");
        });
        assert_eq!(receiver.try_iter().collect::<Vec<_>>(), ["pane", "pane"]);
    }
}
