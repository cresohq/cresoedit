//! Presents the installed release notes once after an app upgrade (macOS and Linux).

use std::{fs, io, path::Path};

use creso_core::{APP_VERSION, CoreError, app_support_dir, atomic_write};
use creso_kit::component::{
    ActiveTheme as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    text::TextView,
};
use creso_kit::{App, FontWeight, ParentElement, SharedString, Styled, Window, div};
use tracing::warn;

use crate::app_state::AppState;

use super::{linux, sparkle::sparkle_paths};

mod links;
mod section;

use section::{Version, notes_since, release_version};

/// The whole changelog (see `build.rs`): the update may skip any number of versions.
const CHANGELOG: &str = include_str!(concat!(env!("OUT_DIR"), "/changelog.md"));

/// The first start of a newer version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Upgrade {
    /// The version used before, unless it was too old to write that down.
    previous: Option<Version>,
    current: Version,
}

impl Upgrade {
    /// What is new, ready to show. Empty while the changelog has nothing about it.
    fn notes(self) -> String {
        links::link_github_refs(&notes_since(CHANGELOG, self.previous, self.current))
    }
}

pub(crate) fn show_release_notes_on_launch(has_previous_session: bool, cx: &App) {
    let task = cx.background_executor().spawn(async move {
        if !is_packaged_build() {
            return Ok(None);
        }
        let upgrade = record_release_launch(&app_support_dir(), APP_VERSION, has_previous_session)?;
        Ok::<_, CoreError>(upgrade.map(Upgrade::notes))
    });

    cx.spawn(async move |cx| match task.await {
        Ok(Some(notes)) => cx.update(|cx| {
            let window = cx.active_window().or_else(|| {
                cx.global::<AppState>()
                    .windows
                    .last()
                    .map(|window| window.handle)
            });
            if let Some(window) = window {
                let _ = window.update(cx, |_, window, cx| open_release_notes(notes, window, cx));
            }
        }),
        Ok(None) => {}
        Err(error) => warn!(%error, "Could not record CresoEdit release launch"),
    })
    .detach();
}

/// Whether a package installed the running build, so `cargo run` builds show no notes.
/// Background only.
fn is_packaged_build() -> bool {
    if cfg!(target_os = "macos") {
        sparkle_paths().is_ok()
    } else {
        linux::installation().is_some()
    }
}

fn open_release_notes(notes: String, window: &mut Window, cx: &mut App) {
    let notes = if notes.is_empty() {
        SharedString::from(tr!(
            "updater.release_notes.read_the_release_notes_using_the"
        ))
    } else {
        SharedString::from(notes)
    };
    let version = SharedString::from(tr!(
        "updater.release_notes.cresoedit",
        app_version = APP_VERSION
    ));
    let release_url = SharedString::from(format!(
        "https://github.com/cresohq/cresoedit/releases/tag/v{APP_VERSION}"
    ));

    window.open_dialog(cx, move |dialog, window, cx| {
        let viewport = window.viewport_size();
        let rem = window.rem_size();
        let theme = cx.theme();
        let release_url = release_url.clone();
        dialog
            .centered()
            .w((rem * 52.0).min(viewport.width * 0.94))
            .h((rem * 34.0).min(viewport.height * 0.80))
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .title(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(tr!("updater.release_notes.whats_changed"))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::NORMAL)
                            .text_color(theme.muted_foreground)
                            .child(version.clone()),
                    ),
            )
            .child(TextView::markdown("release-notes", notes.clone()).selectable(true))
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("release-notes-github")
                            .outline()
                            .label(tr!("updater.release_notes.view_on_github"))
                            .on_click(move |_, _, cx| cx.open_url(&release_url)),
                    )
                    .child(
                        Button::new("release-notes-done")
                            .primary()
                            .label(tr!("common.done"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    });
}

#[expect(
    clippy::disallowed_methods,
    reason = "only called from background executor tasks or worker threads"
)]
fn record_release_launch(
    app_support_dir: &Path,
    version: &str,
    has_previous_session: bool,
) -> Result<Option<Upgrade>, CoreError> {
    let path = app_support_dir.join("last-launched-release");
    let previous = match fs::read_to_string(&path) {
        Ok(previous) => Some(previous),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };

    let Some(current) = release_version(version) else {
        return Ok(None);
    };
    let previous_version = previous
        .as_deref()
        .and_then(|previous| release_version(previous.trim()));
    if previous_version.is_some_and(|previous| previous >= current) {
        return Ok(None);
    }

    fs::create_dir_all(app_support_dir)?;
    atomic_write(&path, version.as_bytes())?;
    // Older CresoEdit releases already save a session but have no version marker.
    let is_upgrade = previous_version.is_some() || (previous.is_none() && has_previous_session);
    Ok(is_upgrade.then_some(Upgrade {
        previous: previous_version,
        current,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Starts these versions one after the other.
    fn launches(
        versions: &[(&str, bool)],
    ) -> Result<Vec<Option<Upgrade>>, Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let launch = |(version, session): &(&str, bool)| {
            record_release_launch(dir.path(), version, *session).map_err(Into::into)
        };
        versions.iter().map(launch).collect()
    }

    fn upgrade(previous: Option<Version>, current: Version) -> Upgrade {
        Upgrade { previous, current }
    }

    #[test]
    fn shows_once_after_upgrading_and_ignores_downgrades() -> Result<(), Box<dyn std::error::Error>>
    {
        let seen = launches(&[
            ("1.1.9", false),
            ("1.1.9", true),
            ("1.1.10", true),
            ("1.1.10", true),
            ("1.1.9", true),
            ("1.1.10", true),
            ("1.4.0", true),
        ])?;
        let first = Some(upgrade(Some((1, 1, 9)), (1, 1, 10)));
        let second = Some(upgrade(Some((1, 1, 10)), (1, 4, 0)));
        assert_eq!(seen, [None, None, first, None, None, None, second]);
        Ok(())
    }

    #[test]
    fn existing_session_gets_release_notes_once_on_migration()
    -> Result<(), Box<dyn std::error::Error>> {
        let seen = launches(&[("1.1.6", true), ("1.1.6", true)])?;
        assert_eq!(seen, [Some(upgrade(None, (1, 1, 6))), None]);
        Ok(())
    }

    #[test]
    fn the_changelog_has_the_notes_of_skipped_versions() {
        let notes = upgrade(Some((4, 5, 0)), (5, 0, 0)).notes();
        let first = notes.find("# 4.6.0\n");
        let second = notes.find("\n# 5.0.0\n");
        assert_eq!(first, Some(0));
        assert!(second > first);
    }
}
