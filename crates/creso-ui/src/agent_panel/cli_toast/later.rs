//! **Later** on the CLI update toast, remembered across restarts.
//!
//! **Later** (and ×) saves the offered set of CLI versions in [`app_state_dir`]. The toast stays
//! hidden while every outdated CLI offers a version from that set, and shows again when a CLI
//! offers a newer version or another CLI becomes outdated.
//!
//! [`app_state_dir`]: creso_core::app_state_dir

use std::path::PathBuf;

use creso_agents::ProviderId;
use creso_kit::{App, Global};

/// File remembering the CLI versions the user answered with **Later**.
const DISMISSED_FILE: &str = "cli-updates-dismissed";

/// One offered CLI update: provider id and the version it offered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OfferedCli {
    provider: String,
    version: String,
}

impl OfferedCli {
    pub(super) fn new(provider: ProviderId, version: Option<&str>) -> Self {
        Self {
            provider: provider.as_str().to_owned(),
            version: version.unwrap_or_default().to_owned(),
        }
    }

    fn matches(&self, provider: ProviderId, version: Option<&str>) -> bool {
        self.provider == provider.as_str() && self.version == version.unwrap_or_default()
    }
}

/// The CLI updates dismissed with **Later**; `None` until the saved set has been read.
#[derive(Default)]
pub(crate) struct CliUpdateLater {
    dismissed: Option<Vec<OfferedCli>>,
}

impl Global for CliUpdateLater {}

impl CliUpdateLater {
    /// Reads the saved set off the UI thread; the toast stays hidden until it is known.
    pub(crate) fn init(cx: &mut App) {
        cx.set_global(Self::default());
        let read = cx.background_executor().spawn(async { read_dismissed() });
        cx.spawn(async move |cx| {
            let dismissed = read.await;
            cx.update(|cx| cx.global_mut::<Self>().dismissed = Some(dismissed));
        })
        .detach();
    }

    /// Whether the toast shows for `offered` (provider and offered version per outdated CLI).
    pub(super) fn shows<'a>(
        cx: &App,
        offered: impl IntoIterator<Item = (ProviderId, Option<&'a str>)>,
    ) -> bool {
        cx.try_global::<Self>()
            .and_then(|later| later.dismissed.as_deref())
            .is_some_and(|dismissed| announce(offered, dismissed))
    }

    /// Remembers `offered` as dismissed, in memory and on disk.
    pub(super) fn dismiss(offered: Vec<OfferedCli>, cx: &mut App) {
        let text = serialize(&offered);
        cx.set_global(Self {
            dismissed: Some(offered),
        });
        cx.background_executor()
            .spawn(async move { save_dismissed(&text) })
            .detach();
    }
}

/// Whether the toast shows: some offered version is not in the dismissed set.
pub(super) fn announce<'a>(
    offered: impl IntoIterator<Item = (ProviderId, Option<&'a str>)>,
    dismissed: &[OfferedCli],
) -> bool {
    offered.into_iter().any(|(provider, version)| {
        !dismissed
            .iter()
            .any(|entry| entry.matches(provider, version))
    })
}

/// One `provider@version` line per entry.
pub(super) fn serialize(offered: &[OfferedCli]) -> String {
    let mut lines: Vec<_> = offered
        .iter()
        .map(|entry| format!("{}@{}", entry.provider, entry.version))
        .collect();
    lines.sort_unstable();
    lines.join("\n")
}

/// Parses [`serialize`] output, skipping malformed lines.
pub(super) fn parse(text: &str) -> Vec<OfferedCli> {
    text.lines()
        .filter_map(|line| line.trim().split_once('@'))
        .filter(|(provider, _)| !provider.is_empty())
        .map(|(provider, version)| OfferedCli {
            provider: provider.to_owned(),
            version: version.to_owned(),
        })
        .collect()
}

fn dismissed_path() -> PathBuf {
    creso_core::app_state_dir().join(DISMISSED_FILE)
}

/// Reads the dismissed set; empty without a saved one.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn read_dismissed() -> Vec<OfferedCli> {
    std::fs::read_to_string(dismissed_path()).map_or_default(|text| parse(&text))
}

#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn save_dismissed(text: &str) {
    let path = dismissed_path();
    if let Some(parent) = path.parent()
        && let Err(error) = std::fs::create_dir_all(parent)
    {
        tracing::warn!(%error, "Could not create the app state folder");
        return;
    }
    if let Err(error) = creso_core::atomic_write(&path, text.as_bytes()) {
        tracing::warn!(%error, "Could not save the dismissed CLI updates");
    }
}

#[cfg(test)]
mod tests;
