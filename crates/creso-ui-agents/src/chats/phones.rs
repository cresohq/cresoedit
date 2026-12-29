//! What paired phones ask for, and what they show.

use std::collections::BTreeMap;
use std::path::PathBuf;

use creso_chats_client::protocol::{Answer, Command};
use creso_chats_client::remote::{RemoteShadow, Snapshots};
use creso_kit::App;
use creso_remote::{GitOverviewDto, RemoteCommand};

use super::{ask, manager_state};
use crate::link::{Link, ManagerState};

/// Lets the logic do what a paired phone asks for.
pub fn remote(mut command: RemoteCommand, cx: &mut App) {
    let answer = command.answer_here();
    let command = Command::Remote {
        command: Box::new(command),
    };
    ask(command, cx, move |answered, _| {
        let answered = answered.inspect_err(|error| {
            tracing::warn!(%error, "The chat logic refused what a phone asks for");
        });
        if let Some(answer) = answer {
            answer(match answered {
                Ok(Answer::Remote(value)) => value,
                _ => None,
            });
        }
    });
}

/// Calls `then` with what the phones show, if that changed since the last call. `git` is the
/// state of the projects windows show.
pub fn remote_state(
    git: BTreeMap<PathBuf, GitOverviewDto>,
    has_phones: bool,
    cx: &mut App,
    then: impl FnOnce(Snapshots, &mut App) + 'static,
) {
    // The logic answers with a difference, so nothing is lost by waiting for the last answer.
    if !cx.has_global::<Link>() || cx.global::<Link>().remote_asked {
        return;
    }
    // Asked several times a second, which only costs while nobody can answer.
    if manager_state(cx).is_some_and(ManagerState::is_down) {
        return;
    }
    let link = cx.global_mut::<Link>();
    link.remote_asked = true;
    let again = std::mem::take(&mut link.remote_again);
    if again {
        link.remote = RemoteShadow::default();
    }
    let command = Command::RemoteState {
        git,
        has_phones,
        again,
    };
    ask(command, cx, |answer, cx| {
        let link = cx.global_mut::<Link>();
        link.remote_asked = false;
        match answer {
            Ok(Answer::RemoteState(Some(changes))) => {
                let snapshots = link.remote.apply(*changes);
                then(snapshots, cx);
            }
            Ok(_) => {}
            // It may not have heard that everything is wanted.
            Err(_) => link.remote_again = true,
        }
    });
}

/// The next [`remote_state`] brings everything: what the last ones brought is gone.
pub fn forget_remote_state(cx: &mut App) {
    if cx.has_global::<Link>() {
        cx.global_mut::<Link>().remote_again = true;
    }
}
