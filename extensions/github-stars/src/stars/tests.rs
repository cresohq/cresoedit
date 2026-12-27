use std::error::Error;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use creso_extension_api::ui::{Event, HostAction, ViewModel};

use super::{Stars, VIEW};
use crate::fetch::Tools;

/// Tests that write and run scripts take turns: a script written while another test starts a
/// process can be inherited open by that process, and running it then fails with "text file
/// busy".
static SCRIPTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn take_turn() -> std::sync::MutexGuard<'static, ()> {
    SCRIPTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Writes an executable shell script.
#[cfg(windows)]
fn script(dir: &Path, name: &str, body: &str) -> Result<PathBuf, Box<dyn Error>> {
    let path = dir.join(format!("{name}.cmd"));
    std::fs::write(&path, format!("@echo off\r\n{body}\r\n"))?;
    Ok(path)
}

#[cfg(unix)]
fn script(dir: &Path, name: &str, body: &str) -> Result<PathBuf, Box<dyn Error>> {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n"))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    Ok(path)
}

fn project(root: &str) -> Vec<Event> {
    vec![
        Event::visibility(VIEW, true),
        Event::project(Some(root.into()), false),
    ]
}

/// Starts the worker and returns a receiver that gets one message per refresh request.
fn started(tools: Tools) -> (Stars, mpsc::Receiver<()>) {
    let (sender, refreshed) = mpsc::channel();
    let mut stars = Stars::default();
    stars.start(tools, None, move || {
        let _ = sender.send(());
    });
    (stars, refreshed)
}

/// Waits until `stars` renders something matching `done`.
fn wait_for(
    stars: &Stars,
    refreshed: &mpsc::Receiver<()>,
    done: impl Fn(&ViewModel) -> bool,
) -> Result<ViewModel, Box<dyn Error>> {
    for _ in 0..50 {
        let model = stars.render();
        if done(&model) {
            return Ok(model);
        }
        let _ = refreshed.recv_timeout(Duration::from_millis(200));
    }
    Err(format!("timed out, last model: {:?}", stars.render()).into())
}

#[test]
fn shows_the_count_of_the_projects_github_repository() -> Result<(), Box<dyn Error>> {
    let _turn = take_turn();
    let dir = tempfile::tempdir()?;
    let git = script(
        dir.path(),
        "git",
        "echo remote.origin.url git@github.com:cresohq/cresoedit.git",
    )?;
    let gh = script(
        dir.path(),
        "gh",
        #[cfg(windows)]
        "if \"%1 %2 %3 %4\"==\"api --hostname github.com repos/cresohq/cresoedit\" echo 1234",
        #[cfg(unix)]
        "[ \"$1 $2 $3 $4\" = \"api --hostname github.com repos/cresohq/cresoedit\" ] && echo 1234",
    )?;
    let (stars, refreshed) = started(Tools {
        gh: Some(gh),
        git: Some(git),
        ssh: None,
    });
    assert_eq!(stars.render(), ViewModel::Hidden);
    stars.apply(project("/work/app"));
    let model = wait_for(
        &stars,
        &refreshed,
        |model| matches!(model, ViewModel::Status { label, .. } if label == "★ 1.2k"),
    )?;
    let ViewModel::Status { tooltip, .. } = model else {
        return Err("not a status item".into());
    };
    assert_eq!(
        tooltip.as_deref(),
        Some("cresohq/cresoedit on GitHub: 1,234 stars")
    );
    let click = stars.activate(true);
    assert_eq!(click.message, None);
    assert_eq!(
        click.action,
        Some(HostAction::OpenUrl {
            url: "https://github.com/cresohq/cresoedit".into()
        })
    );
    assert!(click.validate().is_ok());
    // An older CresoEdit rejects the action, so it gets the text instead.
    let click = stars.activate(false);
    assert_eq!(click.message, tooltip);
    assert_eq!(click.action, None);
    Ok(())
}

#[test]
fn stays_hidden_outside_github_and_explains_a_missing_gh() -> Result<(), Box<dyn Error>> {
    let _turn = take_turn();
    let dir = tempfile::tempdir()?;
    let gitlab = script(
        dir.path(),
        "git",
        "echo remote.origin.url git@gitlab.com:o/r.git",
    )?;
    let (stars, refreshed) = started(Tools {
        gh: None,
        git: Some(gitlab),
        ssh: None,
    });
    stars.apply(project("/work/other"));
    let _ = refreshed.recv_timeout(Duration::from_secs(5));
    assert_eq!(stars.render(), ViewModel::Hidden);
    assert_eq!(stars.activate(true).action, None);

    let github = script(
        dir.path(),
        "git2",
        "echo remote.upstream.url https://github.com/o/r",
    )?;
    let (stars, refreshed) = started(Tools {
        gh: None,
        git: Some(github),
        ssh: None,
    });
    stars.apply(project("/work/app"));
    let model = wait_for(
        &stars,
        &refreshed,
        |model| matches!(model, ViewModel::Status { label, .. } if label == "★ —"),
    )?;
    assert!(matches!(
        model,
        ViewModel::Status { tooltip: Some(text), .. } if text.contains("not installed")
    ));
    Ok(())
}

#[test]
fn a_new_project_drops_the_old_badge_at_once() -> Result<(), Box<dyn Error>> {
    let _turn = take_turn();
    let dir = tempfile::tempdir()?;
    let git = script(
        dir.path(),
        "git",
        "echo remote.origin.url https://github.com/o/r",
    )?;
    let gh = script(dir.path(), "gh", "echo 7")?;
    let (stars, refreshed) = started(Tools {
        gh: Some(gh),
        git: Some(git),
        ssh: None,
    });
    stars.apply(project("/work/a"));
    wait_for(
        &stars,
        &refreshed,
        |model| matches!(model, ViewModel::Status { label, .. } if label == "★ 7"),
    )?;
    stars.apply(vec![Event::project(None, false)]);
    assert_eq!(stars.render(), ViewModel::Hidden);
    Ok(())
}

#[test]
fn an_unreachable_host_is_tried_again_later() {
    use crate::fetch::Remotes;
    use crate::run::Cancel;

    let stars = Stars::default();
    stars.apply(vec![Event::project(
        Some("ssh://dev-box/srv/app".into()),
        true,
    )]);
    let project = stars.state().project;
    stars.resolved(project, &Cancel::default(), &Remotes::Unreachable);
    let first = stars.state().retry;
    assert!(matches!(first, Some((_, 1))));
    stars.resolved(project, &Cancel::default(), &Remotes::Unreachable);
    assert!(matches!(stars.state().retry, Some((_, 2))));
    stars.resolved(
        project,
        &Cancel::default(),
        &Remotes::Read("remote.origin.url https://github.com/o/r".into()),
    );
    assert_eq!(stars.state().retry, None);
    assert!(stars.state().tracker.repo().is_some());
    // A read for an older project changes nothing.
    stars.resolved(
        project.wrapping_sub(1),
        &Cancel::default(),
        &Remotes::Missing,
    );
    assert!(stars.state().tracker.repo().is_some());
}
