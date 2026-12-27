//! Routines overview for the Companion (`GET /api/v1/workspaces/{id}/routines` and the
//! `routines_updated` event). Creating, editing, and running them is in [`manage`].

mod manage;

use creso_pilot::routine::{Routine, RunRecord, RunResult};
use serde::{Deserialize, Serialize};

pub use manage::{
    CreateRoutineRequest, EditRoutineRequest, RoutineAction, RoutineAnswer, RoutineError,
    RoutineFields, RoutineFormDto, RoutineReply, RunRoutineRequest, routine_id_for_request,
    routine_version,
};

/// Chats of a routine listed on the phone (newest first).
const MAX_CHATS: usize = 5;

/// The newest run of a routine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineRunDto {
    /// `running`, `done`, `failed`, `skipped`, or `stopped`.
    pub result: RunResult,
    /// Display label of `result`.
    pub label: String,
    /// Unix seconds when the run started.
    pub started_at: i64,
    /// Unix seconds when it ended.
    pub finished_at: Option<i64>,
    /// Short explanation (why it failed or was skipped).
    pub detail: String,
    /// Newest chat of the run (opens in the Companion's chat view).
    pub chat_id: Option<String>,
    /// Provider display name.
    pub provider: Option<String>,
    /// Started by the schedule (`false` = run by hand).
    pub scheduled: bool,
}

/// One routine as the phone shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineDto {
    /// Routine id.
    pub id: String,
    /// Name.
    pub name: String,
    /// Schedule in words (`Every weekday at 08:00`).
    pub schedule: String,
    /// Unix seconds of the next scheduled run (`None` while paused or after it ended).
    pub next_run_at: Option<i64>,
    /// Paused: no scheduled runs.
    pub paused: bool,
    /// Newest run.
    pub last_run: Option<RoutineRunDto>,
    /// Recent chats of its runs, newest first.
    pub chat_ids: Vec<String>,
}

/// Response of `GET /api/v1/workspaces/{id}/routines`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutinesResponse {
    /// The workspace's routines in desktop order.
    pub routines: Vec<RoutineDto>,
}

/// Maps a routine; `schedule` and `next_run_at` are computed on the desktop (its time zone and
/// clock format).
pub fn routine_dto(routine: &Routine, schedule: String, next_run_at: Option<i64>) -> RoutineDto {
    RoutineDto {
        id: routine.id.clone(),
        name: routine.name.clone(),
        schedule,
        next_run_at,
        paused: routine.paused,
        last_run: routine.last_run().map(run_dto),
        chat_ids: routine
            .chat_ids()
            .take(MAX_CHATS)
            .map(ToOwned::to_owned)
            .collect(),
    }
}

fn run_dto(run: &RunRecord) -> RoutineRunDto {
    RoutineRunDto {
        result: run.result,
        label: run.result.label().to_owned(),
        started_at: run.started_at,
        finished_at: run.finished_at,
        detail: run.detail.clone(),
        chat_id: run.chat_ids.last().cloned(),
        provider: run.provider.map(|p| p.display_name().to_owned()),
        scheduled: run.scheduled,
    }
}

#[cfg(test)]
mod tests {
    use creso_agents::ProviderId;
    use creso_pilot::PilotProvider;
    use creso_pilot::routine::calendar::{CivilDate, TimeOfDay};
    use creso_pilot::routine::schedule::{QuickRepeat, Schedule};
    use creso_pilot::routine::{Routine, RoutineFolder, RunRecord, RunResult};

    use super::routine_dto;

    #[test]
    fn maps_the_newest_run_and_chats() -> Result<(), String> {
        let start = CivilDate::new(2027, 1, 1).ok_or("date")?;
        let mut routine = Routine {
            id: String::from("r1"),
            name: String::from("Triage"),
            prompt: String::from("Triage new issues"),
            schedule: Schedule::quick(QuickRepeat::Weekdays, start, TimeOfDay::default()),
            provider: PilotProvider::new(ProviderId::Claude),
            folder: RoutineFolder::Project,
            catch_up: true,
            paused: true,
            created_at: 0,
            done_until: 0,
            scheduled_runs: 0,
            history: Vec::new(),
        };
        for index in 0..7 {
            let mut run = RunRecord::started(index, true);
            run.result = RunResult::Done;
            run.chat_ids.push(format!("chat-{index}"));
            run.provider = Some(ProviderId::Codex);
            routine.push_run(run);
        }
        let dto = routine_dto(&routine, String::from("Every weekday at 09:00"), None);
        assert!(dto.paused);
        assert_eq!(dto.chat_ids.len(), 5);
        assert_eq!(dto.chat_ids.first().map(String::as_str), Some("chat-6"));
        let last = dto.last_run.ok_or("no run")?;
        assert_eq!(last.label, "Done");
        assert_eq!(last.chat_id.as_deref(), Some("chat-6"));
        assert_eq!(last.provider.as_deref(), Some("Codex"));
        Ok(())
    }
}
