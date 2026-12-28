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

const CHANGELOG: &str = include_str!("../../../../CHANGELOG.md");

pub(crate) fn show_release_notes_on_launch(has_previous_session: bool, cx: &App) {
    let task = cx.background_executor().spawn(async move {
        if !is_packaged_build() {
            return Ok(false);
        }
        record_release_launch(&app_support_dir(), APP_VERSION, has_previous_session)
    });

    cx.spawn(async move |cx| match task.await {
        Ok(true) => cx.update(|cx| {
            let window = cx.active_window().or_else(|| {
                cx.global::<AppState>()
                    .windows
                    .last()
                    .map(|window| window.handle)
            });
            if let Some(window) = window {
                let _ = window.update(cx, |_, window, cx| open_release_notes(window, cx));
            }
        }),
        Ok(false) => {}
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

fn open_release_notes(window: &mut Window, cx: &mut App) {
    let notes = SharedString::from(links::link_github_refs(
        release_notes(CHANGELOG, APP_VERSION)
            .unwrap_or_else(|| tr!("updater.release_notes.read_the_release_notes_using_the")),
    ));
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
) -> Result<bool, CoreError> {
    let path = app_support_dir.join("last-launched-release");
    let previous = match fs::read_to_string(&path) {
        Ok(previous) => Some(previous),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };

    let Some(current) = release_version(version) else {
        return Ok(false);
    };
    let previous_version = previous
        .as_deref()
        .and_then(|previous| release_version(previous.trim()));
    if previous_version.is_some_and(|previous| previous >= current) {
        return Ok(false);
    }

    fs::create_dir_all(app_support_dir)?;
    atomic_write(&path, version.as_bytes())?;
    // Older CresoEdit releases already save a session but have no version marker.
    Ok(previous_version.is_some() || (previous.is_none() && has_previous_session))
}

fn release_version(version: &str) -> Option<(u64, u64, u64)> {
    let (major, rest) = version.split_once('.')?;
    let (minor, patch) = rest.split_once('.')?;
    Some((
        major.parse().ok()?,
        minor.parse().ok()?,
        patch.parse().ok()?,
    ))
}

fn release_notes<'a>(changelog: &'a str, version: &str) -> Option<&'a str> {
    changelog.split("\n## ").skip(1).find_map(|section| {
        let (heading, body) = section.split_once('\n')?;
        let body = body.trim();
        (heading.trim_end() == version && !body.is_empty()).then_some(body)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_once_after_upgrading_and_ignores_downgrades() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        assert!(!record_release_launch(dir.path(), "1.1.9", false)?);
        assert!(!record_release_launch(dir.path(), "1.1.9", true)?);
        assert!(record_release_launch(dir.path(), "1.1.10", true)?);
        assert!(!record_release_launch(dir.path(), "1.1.10", true)?);
        assert!(!record_release_launch(dir.path(), "1.1.9", true)?);
        assert!(!record_release_launch(dir.path(), "1.1.10", true)?);
        assert!(record_release_launch(dir.path(), "1.2.0", true)?);
        Ok(())
    }

    #[test]
    fn existing_session_gets_release_notes_once_on_migration()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        assert!(record_release_launch(dir.path(), "1.1.6", true)?);
        assert!(!record_release_launch(dir.path(), "1.1.6", true)?);
        Ok(())
    }

    #[test]
    fn extracts_the_installed_version_with_its_headings_and_bullets() {
        let changelog = "# Changelog\n\n## Unreleased\n\n- Future\n\n\
                         ## 1.1.10\n\n- Newer\n\n\
                         ## 1.1.1\n\n### Editor\n\n- **Fixed** tabs.\n\n\
                         ## 1.1.0\n\n- Older\n\n## 1.0.0\n\n";
        assert_eq!(
            release_notes(changelog, "1.1.1"),
            Some("### Editor\n\n- **Fixed** tabs.")
        );
        assert_eq!(release_notes(changelog, "1.1.11"), None);
        assert_eq!(release_notes(changelog, "1.0.0"), None);
    }
}
