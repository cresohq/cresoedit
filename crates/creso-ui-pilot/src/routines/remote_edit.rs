//! Creating, editing, and running routines from the Remote Companion.
//!
//! Uses the same [`RoutineProject`] actions as the desktop view. Everything the phone sends is
//! checked again here: an old phone app, or a form that was open for hours, must not save
//! something the desktop form would refuse, or write over a newer change.

#[cfg(test)]
mod tests;

use std::path::Path;

use creso_core::clock::unix_secs_signed;
use creso_kit::{App, Entity};
use creso_pilot::PilotProvider;
use creso_pilot::routine::Routine;
use creso_pilot::routine::next_run::{local_date, system_zone_name, utc_offset_secs};
use creso_remote::{
    CreateRoutineRequest, EditRoutineRequest, RoutineAction, RoutineAnswer, RoutineError,
    RoutineFields, RoutineFormDto, RoutineReply, routine_id_for_request, routine_version,
};
use jiff::tz::TimeZone;

use super::view::default_provider;
use super::{RoutineProject, RoutinesHub};
use crate::automation::{self, Readiness};
use crate::pilot::PilotHub;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

type Answer = Result<RoutineAnswer, RoutineError>;

/// Applies `action` to `project`'s routines and answers the phone.
pub fn handle(project: &Path, action: RoutineAction, reply: RoutineReply, cx: &mut App) {
    // These need the Full Auto confirmation from the Pilot settings.
    let needs_settings = matches!(
        action,
        RoutineAction::NewForm | RoutineAction::EditForm { .. } | RoutineAction::Create(_)
    );
    if !needs_settings {
        answer(project, action, reply, cx);
        return;
    }
    // The runner knows the project by the path its Pilot settings are kept under.
    let project = match loaded(project, cx) {
        Ok(runner) => runner.read(cx).project.clone(),
        Err(err) => return reply.respond(Err(err)),
    };
    with_pilot_settings(&project.clone(), cx, move |cx| {
        answer(&project, action, reply, cx);
    });
}

/// Applies `action` and answers the phone. What the user changed is only reported as saved once
/// it is on disk; starting and stopping a run is done right away.
fn answer(project: &Path, action: RoutineAction, reply: RoutineReply, cx: &mut App) {
    let changes_file = matches!(
        action,
        RoutineAction::Create(_)
            | RoutineAction::Edit { .. }
            | RoutineAction::Delete { .. }
            | RoutineAction::Pause { .. }
            | RoutineAction::Resume { .. }
    );
    let result = apply(project, action, cx);
    let runner = changes_file.then(|| loaded(project, cx).ok()).flatten();
    let (Ok(done), Some(runner)) = (&result, runner) else {
        return reply.respond(result);
    };
    let done = done.clone();
    let saved = runner.update(cx, |runner, cx| runner.saved(cx));
    cx.spawn(async move |_| {
        reply.respond(match saved.recv().await {
            Ok(true) => Ok(done),
            Ok(false) => Err(RoutineError::NotSaved),
            // Routines were turned off meanwhile.
            Err(_) => Err(RoutineError::Off),
        });
    })
    .detach();
}

fn apply(project: &Path, action: RoutineAction, cx: &mut App) -> Answer {
    let runner = loaded(project, cx)?;
    match action {
        RoutineAction::NewForm => form(&runner, None, cx),
        RoutineAction::EditForm { id } => form(&runner, Some(&id), cx),
        RoutineAction::Create(request) => create(&runner, *request, cx),
        RoutineAction::Edit { id, request } => edit(&runner, id, *request, cx),
        RoutineAction::Run { id, request_id } => run(&runner, &id, request_id, cx),
        // Deleted before, but not on disk yet: the repeat tries to write it again.
        RoutineAction::Delete { id } if runner.read(cx).is_deletion_unsaved(&id) => {
            Ok(RoutineAnswer::Done)
        }
        RoutineAction::Delete { id } => on_existing(&runner, &id, cx, RoutineProject::remove),
        RoutineAction::Stop { id } => on_existing(&runner, &id, cx, RoutineProject::stop_run),
        RoutineAction::Pause { id } => on_existing(&runner, &id, cx, |runner, id, cx| {
            runner.set_paused(id, true, cx);
        }),
        RoutineAction::Resume { id } => on_existing(&runner, &id, cx, |runner, id, cx| {
            runner.set_paused(id, false, cx);
        }),
    }
}

/// The project's runner with its routines loaded.
fn loaded(project: &Path, cx: &mut App) -> Result<Entity<RoutineProject>, RoutineError> {
    let runner = RoutinesHub::project(project, cx).ok_or(RoutineError::Off)?;
    let state = runner.read(cx);
    if state.routines.is_some() {
        Ok(runner)
    } else if state.error.is_some() {
        Err(RoutineError::Unreadable)
    } else {
        Err(RoutineError::Loading)
    }
}

/// Runs `then` once the project's Pilot settings are loaded: at once when they are, otherwise
/// after they were read from disk.
fn with_pilot_settings(project: &Path, cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    let pilot = PilotHub::project(project, cx);
    pilot.update(cx, |pilot, cx| pilot.ensure_loaded(cx));
    if pilot.read(cx).settings.is_some() {
        then(cx);
        return;
    }
    let (loaded, wait) = async_channel::bounded::<()>(1);
    let observer = cx.observe(&pilot, move |pilot, cx| {
        if pilot.read(cx).settings.is_some() {
            let _ = loaded.try_send(());
        }
    });
    cx.spawn(async move |cx| {
        let _ = wait.recv().await;
        drop(observer);
        cx.update(then);
    })
    .detach();
}

/// Refuses to confirm Full Auto when the Pilot settings could not be read: saving the
/// confirmation would replace the file with defaults.
fn settings_readable(project: &Path, cx: &App) -> Result<(), RoutineError> {
    let unreadable =
        PilotHub::get(project, cx).is_some_and(|pilot| pilot.read(cx).settings_error.is_some());
    if unreadable {
        Err(RoutineError::Unreadable)
    } else {
        Ok(())
    }
}

fn full_auto_confirmed(project: &Path, cx: &App) -> bool {
    PilotHub::get(project, cx)
        .and_then(|pilot| {
            pilot
                .read(cx)
                .settings
                .as_ref()
                .map(|s| s.full_auto_confirmed)
        })
        .unwrap_or(false)
}

/// What the form for routine `id`, or for a new one, starts with.
fn form(runner: &Entity<RoutineProject>, id: Option<&str>, cx: &App) -> Answer {
    let state = runner.read(cx);
    let now = unix_secs_signed();
    let tz = TimeZone::system();
    let today = local_date(now, &tz).ok_or(RoutineError::Loading)?;
    let (version, fields) = if let Some(id) = id {
        let routine = state.routine(id).ok_or(RoutineError::Gone)?;
        (Some(routine_version(routine)), RoutineFields::of(routine))
    } else {
        settings_readable(&state.project, cx)?;
        (
            None,
            RoutineFields::for_new(today, default_provider(&state.project, cx)),
        )
    };
    Ok(RoutineAnswer::Form(Box::new(RoutineFormDto {
        id: id.map(ToOwned::to_owned),
        version,
        fields,
        today: today.to_string(),
        time_zone: system_zone_name(),
        utc_offset_secs: utc_offset_secs(now, &tz),
        full_auto_confirmed: full_auto_confirmed(&state.project, cx),
    })))
}

/// The routine `fields` describe, when it can be saved. The agent and account of `current` stay
/// usable, like in the desktop form.
fn checked(
    fields: RoutineFields,
    id: String,
    current: Option<&Routine>,
    project: &Path,
    cx: &App,
) -> Result<Routine, RoutineError> {
    let now = unix_secs_signed();
    let today = local_date(now, &TimeZone::system()).ok_or(RoutineError::Loading)?;
    let mut routine = fields.into_routine(id, today, now)?;
    let kept = current.map(|current| &current.provider);
    check_agent(&routine.provider, kept, project, cx)?;
    if let Some(kept) = kept {
        routine.provider.priority = kept.priority;
    }
    Ok(routine)
}

fn check_agent(
    wanted: &PilotProvider,
    kept: Option<&PilotProvider>,
    project: &Path,
    cx: &App,
) -> Result<(), RoutineError> {
    let provider = wanted.provider;
    let same_agent = kept.is_some_and(|kept| kept.provider == provider);
    let profiles = cx.try_global::<SharedAgentProfiles>();
    if !same_agent {
        let enabled = profiles.is_some_and(|p| p.config.is_provider_enabled(provider));
        // Whether it is installed is only known after the agents were looked up.
        let missing = automation::host(cx).is_some_and(|host| {
            matches!(host.readiness(project, cx), Readiness::Ready)
                && !host.is_installed(provider, cx)
        });
        if !enabled || missing {
            return Err(RoutineError::agent_unavailable(provider));
        }
    }
    let same_account = same_agent && kept.is_some_and(|kept| kept.profile_id == wanted.profile_id);
    let known = wanted.profile_id.as_deref().is_none_or(|id| {
        profiles
            .and_then(|p| p.config.profile_by_id(id))
            .is_some_and(|profile| profile.provider == provider)
    });
    if same_account || known {
        Ok(())
    } else {
        Err(RoutineError::unknown_account(provider))
    }
}

fn create(runner: &Entity<RoutineProject>, request: CreateRoutineRequest, cx: &mut App) -> Answer {
    let state = runner.read(cx);
    let project = state.project.clone();
    let id = routine_id_for_request(&request.request_id);
    let current = state.routine(&id);
    let routine = checked(request.fields, id.clone(), current, &project, cx)?;
    let version = routine_version(&routine);
    let saved_by_form = state.recent.created_version(&id);
    if let Some(current) = current {
        // The first answer was lost. The form may have been changed since, but nobody else may
        // have changed the routine.
        let now = routine_version(current);
        if now == version {
            return Ok(RoutineAnswer::Saved { id });
        }
        if saved_by_form != Some(now.as_str()) {
            return Err(RoutineError::Changed);
        }
    } else if saved_by_form.is_some() {
        return Err(RoutineError::Gone);
    } else if !full_auto_confirmed(&project, cx) {
        settings_readable(&project, cx)?;
        if !request.confirm_full_auto {
            return Err(RoutineError::NeedsConfirmation);
        }
        PilotHub::project(&project, cx).update(cx, |pilot, cx| {
            pilot.update_settings(|settings| settings.full_auto_confirmed = true, cx);
        });
    }
    runner.update(cx, |runner, cx| {
        runner.recent.note_created(&id, version);
        runner.upsert(routine, cx);
    });
    Ok(RoutineAnswer::Saved { id })
}

fn edit(
    runner: &Entity<RoutineProject>,
    id: String,
    request: EditRoutineRequest,
    cx: &mut App,
) -> Answer {
    let state = runner.read(cx);
    let current = state.routine(&id).ok_or(RoutineError::Gone)?;
    let version = routine_version(current);
    let routine = checked(
        request.fields,
        id.clone(),
        Some(current),
        &state.project,
        cx,
    )?;
    if version != request.version {
        // The same edit again after a lost answer is done already.
        return if version == routine_version(&routine) {
            Ok(RoutineAnswer::Saved { id })
        } else {
            Err(RoutineError::Changed)
        };
    }
    runner.update(cx, |runner, cx| runner.upsert(routine, cx));
    Ok(RoutineAnswer::Saved { id })
}

fn run(runner: &Entity<RoutineProject>, id: &str, request_id: String, cx: &mut App) -> Answer {
    let state = runner.read(cx);
    let routine = state.routine(id).ok_or(RoutineError::Gone)?;
    if state.recent.has_run(id, &request_id) {
        return Ok(RoutineAnswer::Done);
    }
    if routine.is_running() || state.agent_went_on(id, cx) {
        return Err(RoutineError::Running);
    }
    // Without a window, nothing has looked for the agents yet: the run would find none.
    let project = state.project.clone();
    let ready = automation::host(cx).is_some_and(|host| {
        host.ensure_cli_detection(cx);
        matches!(host.readiness(&project, cx), Readiness::Ready)
    });
    if !ready {
        return Err(RoutineError::Loading);
    }
    runner.update(cx, |runner, cx| {
        runner.recent.note_run(id, request_id);
        runner.start_run(id, false, cx);
    });
    Ok(RoutineAnswer::Done)
}

/// Applies `action` to routine `id` if it still exists.
fn on_existing(
    runner: &Entity<RoutineProject>,
    id: &str,
    cx: &mut App,
    action: impl FnOnce(&mut RoutineProject, &str, &mut creso_kit::Context<'_, RoutineProject>),
) -> Answer {
    if runner.read(cx).routine(id).is_none() {
        return Err(RoutineError::Gone);
    }
    runner.update(cx, |runner, cx| action(runner, id, cx));
    Ok(RoutineAnswer::Done)
}
