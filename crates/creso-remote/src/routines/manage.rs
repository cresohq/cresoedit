//! Creating, editing, and running routines from the Companion: what the phone sends, what the
//! desktop answers, and the checks that need no desktop. The desktop applies the actions
//! (`creso-ui-pilot`, `routines/remote_edit.rs`).

#[cfg(test)]
mod tests;

use creso_agents::ProviderId;
use creso_pilot::routine::agent_input::{parse_schedule, schedule_value};
use creso_pilot::routine::calendar::{CivilDate, TimeOfDay};
use creso_pilot::routine::schedule::{QuickRepeat, Schedule};
use creso_pilot::routine::{Routine, RoutineFolder};
use creso_pilot::{PilotProvider, PilotThinking};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Everything the routine form edits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineFields {
    /// Name.
    pub name: String,
    /// Prompt of every run.
    pub prompt: String,
    /// Schedule in the form of [`parse_schedule`].
    pub schedule: Value,
    /// Agent that runs the routine.
    pub provider: ProviderId,
    /// Account (`None` = the agent's active account).
    #[serde(default)]
    pub profile_id: Option<String>,
    /// Model (`None` = the default model).
    #[serde(default)]
    pub model: Option<String>,
    /// Thinking level (`None` = the default level).
    #[serde(default)]
    pub thinking: Option<PilotThinking>,
    /// Project folder or own worktree.
    pub folder: RoutineFolder,
    /// Run once after missed times.
    pub catch_up: bool,
}

impl RoutineFields {
    /// The form values of `routine`.
    #[must_use]
    pub fn of(routine: &Routine) -> Self {
        Self {
            name: routine.name.clone(),
            prompt: routine.prompt.clone(),
            schedule: schedule_value(&routine.schedule),
            provider: routine.provider.provider,
            profile_id: routine.provider.profile_id.clone(),
            model: routine.provider.model.clone(),
            thinking: routine.provider.thinking.clone(),
            folder: routine.folder,
            catch_up: routine.catch_up,
        }
    }

    /// The values the form for a new routine starts with: every weekday at 09:00 in the project
    /// folder with `provider`, catching up a missed run.
    #[must_use]
    pub fn for_new(today: CivilDate, provider: PilotProvider) -> Self {
        let schedule = Schedule::quick(QuickRepeat::Weekdays, today, TimeOfDay::default());
        Self {
            name: String::new(),
            prompt: String::new(),
            schedule: schedule_value(&schedule),
            provider: provider.provider,
            profile_id: provider.profile_id,
            model: provider.model,
            thinking: provider.thinking,
            folder: RoutineFolder::Project,
            catch_up: true,
        }
    }

    /// The routine `id` these values describe, starting to count at `now` (Unix seconds).
    ///
    /// # Errors
    ///
    /// Why the values cannot be saved.
    pub fn into_routine(
        self,
        id: String,
        today: CivilDate,
        now: i64,
    ) -> Result<Routine, RoutineError> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(RoutineError::Invalid("Give the routine a name.".into()));
        }
        let prompt = self.prompt.trim();
        if prompt.is_empty() {
            return Err(RoutineError::Invalid(
                "Write the prompt the agent runs.".into(),
            ));
        }
        let schedule = parse_schedule(&self.schedule, today).map_err(RoutineError::Invalid)?;
        let filled = |text: Option<String>| text.filter(|text| !text.trim().is_empty());
        Ok(Routine {
            id,
            name: name.to_owned(),
            prompt: prompt.to_owned(),
            schedule,
            provider: PilotProvider {
                provider: self.provider,
                profile_id: filled(self.profile_id),
                model: filled(self.model),
                thinking: self.thinking,
                priority: 0,
            },
            folder: self.folder,
            catch_up: self.catch_up,
            paused: false,
            created_at: now,
            done_until: now,
            scheduled_runs: 0,
            history: Vec::new(),
        })
    }
}

/// Fingerprint of what the form edits. Runs and pausing do not change it, so an edit is only
/// refused when the values it started from were changed.
#[must_use]
pub fn routine_version(routine: &Routine) -> String {
    let values = serde_json::to_vec(&RoutineFields::of(routine)).unwrap_or_default();
    short_hash(&values)
}

/// Id of the routine that the create request `request_id` makes. The same request always means
/// the same routine, so sending it again cannot create a second one, even after a restart.
#[must_use]
pub fn routine_id_for_request(request_id: &str) -> String {
    format!("r{}", short_hash(request_id.trim().as_bytes()))
}

fn short_hash(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    hex::encode(digest.get(..12).unwrap_or_default())
}

/// Response of `GET …/routines/new` and `GET …/routines/{id}`: what the form starts with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineFormDto {
    /// Routine id (`None` = a new routine).
    pub id: Option<String>,
    /// [`routine_version`] to send back with an edit (`None` = a new routine).
    pub version: Option<String>,
    /// Current values, or the defaults of a new routine.
    #[serde(flatten)]
    pub fields: RoutineFields,
    /// Today on the computer (`YYYY-MM-DD`).
    pub today: String,
    /// The computer's time zone, which all times of the schedule are in (`Europe/Berlin`).
    pub time_zone: Option<String>,
    /// Seconds the computer's clock is ahead of UTC now.
    pub utc_offset_secs: i32,
    /// Whether the project's Full Auto warning was confirmed. Without it a new routine needs
    /// [`CreateRoutineRequest::confirm_full_auto`].
    pub full_auto_confirmed: bool,
}

/// Request payload for `POST /api/v1/workspaces/{id}/routines`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateRoutineRequest {
    /// Client-chosen id of this form; sending it again never creates a second routine.
    pub request_id: String,
    /// The user read the Full Auto warning and agreed (remembered for the project).
    #[serde(default)]
    pub confirm_full_auto: bool,
    /// The new routine.
    #[serde(flatten)]
    pub fields: RoutineFields,
}

/// Request payload for `PUT /api/v1/workspaces/{id}/routines/{routine_id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditRoutineRequest {
    /// [`RoutineFormDto::version`] the edit started from.
    pub version: String,
    /// The new values.
    #[serde(flatten)]
    pub fields: RoutineFields,
}

/// Request payload for `POST …/routines/{routine_id}/run`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRoutineRequest {
    /// Client-chosen id of this press; sending it again never starts a second run.
    pub request_id: String,
}

/// What the phone wants done with a project's routines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoutineAction {
    /// Values of the form for a new routine.
    NewForm,
    /// Values of the form for an existing routine.
    EditForm {
        /// Routine id.
        id: String,
    },
    /// Create a routine.
    Create(Box<CreateRoutineRequest>),
    /// Replace the values of a routine.
    Edit {
        /// Routine id.
        id: String,
        /// Version and new values.
        request: Box<EditRoutineRequest>,
    },
    /// Delete a routine; its chats stay.
    Delete {
        /// Routine id.
        id: String,
    },
    /// Start a run now.
    Run {
        /// Routine id.
        id: String,
        /// [`RunRoutineRequest::request_id`].
        request_id: String,
    },
    /// Stop the run in progress.
    Stop {
        /// Routine id.
        id: String,
    },
    /// No more scheduled runs until resumed.
    Pause {
        /// Routine id.
        id: String,
    },
    /// Run on schedule again.
    Resume {
        /// Routine id.
        id: String,
    },
}

impl RoutineAction {
    /// Whether the action lets an agent work in Full Auto. These follow **Allow remote
    /// approvals**; the others only read, or end work.
    #[must_use]
    pub const fn starts_work(&self) -> bool {
        match self {
            Self::Create(_) | Self::Edit { .. } | Self::Run { .. } | Self::Resume { .. } => true,
            Self::NewForm
            | Self::EditForm { .. }
            | Self::Delete { .. }
            | Self::Stop { .. }
            | Self::Pause { .. } => false,
        }
    }
}

/// Answer to a [`RoutineAction`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoutineAnswer {
    /// Values of the form.
    Form(Box<RoutineFormDto>),
    /// Created or changed.
    Saved {
        /// Routine id.
        id: String,
    },
    /// Done, nothing to report.
    Done,
}

/// Why a [`RoutineAction`] was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoutineError {
    /// Routines are turned off, or the project is no longer open.
    Off,
    /// The project's routines, chats, or agents are still loading.
    Loading,
    /// `routines.json` could not be read; nothing is saved over it.
    Unreadable,
    /// The routine does not exist (any more).
    Gone,
    /// The routine was changed after the form was opened.
    Changed,
    /// The Full Auto warning has to be confirmed first.
    NeedsConfirmation,
    /// The change was made, but writing it to disk failed.
    NotSaved,
    /// The routine runs already.
    Running,
    /// The values cannot be saved.
    Invalid(String),
}

impl RoutineError {
    /// `provider` is turned off or not installed.
    #[must_use]
    pub fn agent_unavailable(provider: ProviderId) -> Self {
        let name = provider.display_name();
        Self::Invalid(format!(
            "{name} is turned off or not installed on the computer. Pick another agent."
        ))
    }

    /// The account was removed, or belongs to another agent.
    #[must_use]
    pub fn unknown_account(provider: ProviderId) -> Self {
        let name = provider.display_name();
        Self::Invalid(format!(
            "This {name} account is no longer on the computer. Pick another one."
        ))
    }

    /// Stable name for clients.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Loading => "loading",
            Self::Unreadable => "unreadable",
            Self::Gone => "gone",
            Self::Changed => "changed",
            Self::NeedsConfirmation => "confirm_full_auto",
            Self::NotSaved => "not_saved",
            Self::Running => "running",
            Self::Invalid(_) => "invalid",
        }
    }

    /// Message shown on the phone.
    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            Self::Off => {
                "Routines are turned off in CresoEdit, or this project is no longer open there."
            }
            Self::Loading => "CresoEdit is still loading this project. Try again in a moment.",
            Self::Unreadable => {
                "CresoEdit could not read this project's routines or Creso Pilot settings, so nothing was changed. Those views on the computer show why."
            }
            Self::Gone => "This routine was deleted.",
            Self::Changed => {
                "This routine was changed on the computer or another phone after you opened it."
            }
            Self::NeedsConfirmation => "Confirm first that routines run agents without asking you.",
            Self::NotSaved => {
                "CresoEdit could not write this change to disk, so it is lost when CresoEdit closes. The Routines view on the computer shows why. Try again."
            }
            Self::Running => "This routine is running already.",
            Self::Invalid(problem) => problem,
        }
    }
}

/// Completion of a [`RoutineAction`] requested by an HTTP client.
#[derive(Debug, Clone)]
pub struct RoutineReply(async_channel::Sender<Result<RoutineAnswer, RoutineError>>);

impl RoutineReply {
    /// A reply and the receiver of its result.
    #[must_use]
    pub fn new() -> (
        Self,
        async_channel::Receiver<Result<RoutineAnswer, RoutineError>>,
    ) {
        let (sender, receiver) = async_channel::bounded(1);
        (Self(sender), receiver)
    }

    /// Returns the result to the requesting client.
    pub fn respond(self, result: Result<RoutineAnswer, RoutineError>) {
        let _ = self.0.try_send(result);
    }
}

impl PartialEq for RoutineReply {
    fn eq(&self, other: &Self) -> bool {
        self.0.same_channel(&other.0)
    }
}

impl Eq for RoutineReply {}
