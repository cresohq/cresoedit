//! Notices when the user allowed a repository Git did not trust (`safe.directory`).
//!
//! The command from the Git panel changes the global Git configuration, which no project watcher
//! sees. While the panel shows it, the usual refreshes ask Git again. Repositories that open
//! normally, and projects without one, never get here.

use std::sync::Arc;

use creso_git::{GitError, GitRepo, UntrustedRepository};
use creso_kit::{Context, Window};

use crate::workspace::CresoWorkspace;

/// Why Git refused the repository, if it did.
const fn refusal<T>(discovered: &Result<T, GitError>) -> Option<&UntrustedRepository> {
    match discovered {
        Err(GitError::Untrusted(untrusted)) => Some(untrusted),
        _ => None,
    }
}

/// Whether Git looked at the folder at all. Without a connection to its host, for example, the
/// error says nothing about the repository.
const fn has_answer<T>(discovered: &Result<T, GitError>) -> bool {
    matches!(
        discovered,
        Ok(_) | Err(GitError::NotARepository(_) | GitError::Untrusted(_))
    )
}

/// Shows or removes the notice after a discovery. It stays when Git gave no answer.
pub(super) fn update_notice<T>(
    shown: &mut Option<Arc<UntrustedRepository>>,
    discovered: &Result<T, GitError>,
) {
    if has_answer(discovered) {
        *shown = refusal(discovered).cloned().map(Arc::new);
    }
}

/// Asks Git again about a repository it refused, and opens it once it is allowed.
pub(super) fn recheck(
    workspace: &mut CresoWorkspace,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    if workspace.git.discover_epoch != 0 {
        // A discovery or another recheck is running.
        return;
    }
    let Some(untrusted) = workspace.git.untrusted.clone() else {
        return;
    };
    workspace.git.discover_epoch = 1;
    cx.spawn_in(window, async move |this, cx| {
        let probe = Arc::clone(&untrusted);
        let discovered = cx
            .background_executor()
            .spawn(async move { GitRepo::discover(&probe.path) })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            let still_shown = ws
                .git
                .untrusted
                .as_ref()
                .is_some_and(|shown| Arc::ptr_eq(shown, &untrusted));
            if ws.git.discover_epoch != 1 || !still_shown {
                // A discovery replaced this recheck.
                return;
            }
            ws.git.discover_epoch = 0;
            if !has_answer(&discovered) {
                return;
            }
            match refusal(&discovered) {
                None => ws.discover_and_refresh_git(&untrusted.path, window, cx),
                Some(refusal) if *refusal != *untrusted => {
                    ws.git.untrusted = Some(Arc::new(refusal.clone()));
                    cx.notify();
                }
                Some(_) => {}
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{UntrustedRepository, update_notice};
    use creso_git::GitError;

    fn untrusted() -> UntrustedRepository {
        UntrustedRepository {
            path: "/srv/app".into(),
            trust_command: String::from("git config --global --add safe.directory /srv/app"),
        }
    }

    /// The notice after `discovered`, starting with or without one.
    fn notice_after(shown: bool, discovered: &Result<(), GitError>) -> bool {
        let mut notice = shown.then(|| Arc::new(untrusted()));
        update_notice(&mut notice, discovered);
        notice.is_some()
    }

    #[test]
    fn only_a_refusal_shows_the_notice() {
        assert!(notice_after(false, &Err(GitError::Untrusted(untrusted()))));
        let missing = Err(GitError::NotARepository("/srv/app".into()));
        assert!(!notice_after(false, &missing));
        assert!(!notice_after(true, &missing));
        assert!(!notice_after(true, &Ok(())));
    }

    #[test]
    fn a_lost_connection_does_not_change_the_notice() {
        let offline = Err(GitError::Io(std::io::ErrorKind::NotConnected.into()));
        let closed = Err(GitError::command_failed(
            &["rev-parse"],
            "",
            "Connection to devbox closed.",
        ));
        for lost in [offline, closed] {
            assert!(notice_after(true, &lost));
            assert!(!notice_after(false, &lost));
        }
    }
}
