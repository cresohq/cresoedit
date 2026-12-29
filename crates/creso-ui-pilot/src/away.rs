//! What Creso Pilot and Routines need for a project of another computer. They run there; the views
//! here show what that computer tells and press its buttons.

mod pilot;

use std::path::Path;

use creso_chats_client::computers::ComputerState;
use creso_chats_client::protocol::{AboutComputer, AwayProject, Command};
use creso_core::clock::unix_secs_signed;
use creso_kit::{App, Context, WeakEntity, Window};
use creso_ui_agents::away::{Computer, computer_of};
use creso_ui_agents::chats;
use jiff::Timestamp;
use jiff::tz::{Offset, TimeZone};

use crate::routines::format::time_label;
use crate::{WindowAction, WindowActions};

pub use pilot::AwayPilotView;

/// Half a year, so that two zones with other summer times are told apart.
const HALF_A_YEAR_SECS: i64 = 182 * 24 * 60 * 60;

/// The project a view shows, as its computer told it last.
pub(crate) struct There<'a> {
    pub(crate) computer: &'a Computer,
    pub(crate) about: &'a AboutComputer,
    pub(crate) project: &'a AwayProject,
}

impl<'a> There<'a> {
    pub(crate) fn of(project: &Path, cx: &'a App) -> Option<Self> {
        let computer = computer_of(project, cx)?;
        let about = computer.about.as_deref()?;
        let project = about.projects.iter().find(|there| there.path == project)?;
        Some(Self {
            computer,
            about,
            project,
        })
    }

    /// Whether its buttons do something now.
    pub(crate) fn works(&self) -> bool {
        self.computer.state == ComputerState::Connected && self.about.editor_open
    }

    /// Says which clock the times are of, when it is another one than here.
    pub(crate) fn clock_note(&self, twelve_hour: bool) -> Option<String> {
        let now = unix_secs_signed();
        let zone = zone(self.about);
        differs(&zone, &TimeZone::system(), now).then(|| {
            tr!(
                "computers.window.time_zone",
                name = self.computer.name,
                time = time_label(now, &zone, twelve_hour)
            )
        })
    }
}

/// The clock of the other computer.
pub(crate) fn zone(about: &AboutComputer) -> TimeZone {
    let named = about.time_zone.as_deref();
    named
        .and_then(|name| TimeZone::get(name).ok())
        .or_else(|| {
            Some(TimeZone::fixed(
                Offset::from_seconds(about.utc_offset_secs).ok()?,
            ))
        })
        .unwrap_or(TimeZone::UTC)
}

/// Whether two clocks show different times now or in the other half of the year.
fn differs(one: &TimeZone, other: &TimeZone, now: i64) -> bool {
    [now, now + HALF_A_YEAR_SECS].into_iter().any(|at| {
        Timestamp::from_second(at).is_ok_and(|at| one.to_offset(at) != other.to_offset(at))
    })
}

/// Shows a chat of the project, which is restored first when it is archived. `failed` gets the
/// reason when that does not work.
pub(crate) fn open_chat<V: 'static>(
    project: &Path,
    chat_id: String,
    host: &WindowActions,
    failed: impl FnOnce(&mut V, String, &mut Context<'_, V>) + 'static,
    window: &mut Window,
    cx: &mut Context<'_, V>,
) {
    if chats::chat_by_id(project, &chat_id, cx).is_some() {
        host.dispatch(WindowAction::ShowChat(chat_id), window, cx);
        return;
    }
    let command = Command::Restore {
        project: project.to_path_buf(),
        chat_id: chat_id.clone(),
    };
    let host = host.clone();
    let view: WeakEntity<V> = cx.weak_entity();
    let window = window.window_handle();
    chats::ask(command, cx, move |answer, cx| match answer {
        Ok(_) => {
            // The window may be closed by now.
            let _ = window.update(cx, |_, window, cx| {
                host.dispatch(WindowAction::ShowChat(chat_id), window, cx);
            });
        }
        Err(error) => {
            let reason = tr!("routines.view.could_not_open_the_chat", err = error.text());
            let _ = view.update(cx, |view, cx| failed(view, reason, cx));
        }
    });
}

#[cfg(test)]
mod tests {
    use creso_chats_client::protocol::AboutComputer;
    use jiff::tz::TimeZone;

    use super::{differs, zone};

    /// 2026-12-29, 12:00 UTC.
    const WINTER: i64 = 1_798_545_600;

    fn about(name: Option<&str>, utc_offset_secs: i32) -> AboutComputer {
        AboutComputer {
            time_zone: name.map(ToOwned::to_owned),
            utc_offset_secs,
            ..AboutComputer::default()
        }
    }

    #[test]
    fn clocks_are_compared_all_year() -> Result<(), jiff::Error> {
        let berlin = TimeZone::get("Europe/Berlin")?;
        let cases = [
            ("the same", Some("Europe/Berlin"), 0, false),
            ("the same times", Some("Europe/Paris"), 0, false),
            ("another", Some("America/New_York"), 0, true),
            ("other only in summer", Some("Africa/Lagos"), 0, true),
            ("only an offset", None, 7200, true),
            ("a name nobody knows", Some("Mars/Base"), -3600, true),
        ];
        for (case, name, offset, other) in cases {
            let there = zone(&about(name, offset));
            assert_eq!(differs(&there, &berlin, WINTER), other, "{case}");
        }
        Ok(())
    }
}
