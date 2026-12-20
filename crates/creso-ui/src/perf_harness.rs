//! Render-count regression harness.
//!
//! Each scenario boots a real [`CresoWorkspace`](crate::workspace::CresoWorkspace) in a headless
//! GPUI test window, replays user input, and counts the `creso_render` spans each view records
//! (`render_span!`). The counts are deterministic, so they are compared exactly against
//! `crates/creso-ui/perf-baseline.json` (`perf-baseline-linux.json` on Linux,
//! `perf-baseline-windows.json` on Windows): more renders than the baseline is a regression,
//! fewer means the baseline must be lowered.
//!
//! The scenarios read and write CresoEdit's config files, so they only run inside a throwaway
//! `HOME` prepared by `scripts/perf-check.sh` (which `scripts/check.sh` calls).

mod baseline;
mod fixture;
mod scenarios;
#[cfg(not(target_os = "linux"))]
mod workbook_fixture;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use tracing::{Subscriber, span};
use tracing_subscriber::layer::{Context, Layer};

/// Render counts per view or render function name.
pub(super) type Counts = BTreeMap<String, u64>;

/// Counts `creso_render` spans by name.
#[derive(Clone, Default)]
struct RenderCounter(Arc<Mutex<BTreeMap<&'static str, u64>>>);

impl RenderCounter {
    fn snapshot(&self) -> BTreeMap<&'static str, u64> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl<S: Subscriber> Layer<S> for RenderCounter {
    fn on_new_span(&self, attrs: &span::Attributes<'_>, _: &span::Id, _: Context<'_, S>) {
        let metadata = attrs.metadata();
        if metadata.target() == "creso_render" {
            *self
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(metadata.name())
                .or_default() += 1;
        }
    }
}

/// Renders recorded after `before`, without names that did not render.
fn counts_since(
    before: &BTreeMap<&'static str, u64>,
    after: &BTreeMap<&'static str, u64>,
) -> Counts {
    after
        .iter()
        .filter_map(|(name, total)| {
            let delta = total.saturating_sub(before.get(name).copied().unwrap_or(0));
            (delta > 0).then(|| ((*name).to_owned(), delta))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::prelude::*;

    #[test]
    fn counts_only_new_render_spans() {
        let counter = RenderCounter::default();
        let subscriber = tracing_subscriber::registry().with(counter.clone());
        tracing::subscriber::with_default(subscriber, || {
            let _boot = tracing::trace_span!(target: "creso_render", "pane");
            let before = counter.snapshot();
            let _first = tracing::trace_span!(target: "creso_render", "pane");
            let _second = tracing::trace_span!(target: "creso_render", "status_bar");
            let _other = tracing::trace_span!("background");
            let counts = counts_since(&before, &counter.snapshot());
            assert_eq!(
                counts,
                Counts::from([("pane".to_owned(), 1), ("status_bar".to_owned(), 1)])
            );
        });
    }
}
