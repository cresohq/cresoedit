//! Checks of list items (snippets, chat skills, accounts, tasks, routines) and Pilot settings.

use creso_agents::ProviderId;
use creso_agents::creso_mcp::setup::{ChangeRequest, EditAction};
use creso_core::LanguageId;
use creso_core::prompt_skills::PromptSkills;
use creso_core::snippets::snippet_language_id;
use creso_pilot::PilotProvider;
use creso_pilot::routine::agent_input::parse_schedule;
use creso_pilot::routine::{Routine, RoutineFolder, new_routine_id};
use creso_projects::ProjectTask;
use creso_projects::tasks::validate_tasks;
use serde_json::Value;

use super::{row, show};
use crate::agent_setup::context::SetupContext;
use crate::agent_setup::plan::{
    ConfigEdit, Edit, PlannedChange, ProfileEdit, SnippetEdit, SnippetEntry, TaskEdit,
};

/// Shown under every routine: its runs do not ask before acting.
pub(crate) const FULL_AUTO_NOTE: &str =
    "Routines run in Full Auto: the agent works without asking for approval.";

pub(super) fn snippet(
    request: &ChangeRequest,
    ctx: &SetupContext,
) -> Result<PlannedChange, String> {
    let ChangeRequest::Snippet {
        action,
        language,
        name,
        prefix,
        body,
        description,
    } = request
    else {
        return Err(String::from("Not a snippet change."));
    };
    let language = LanguageId::from_vscode_id(language)
        .map(snippet_language_id)
        .ok_or_else(|| format!("Unknown snippet language `{language}`."))?;
    let exists = ctx
        .disk
        .snippets
        .get(language)
        .is_some_and(|names| names.iter().any(|known| known == name));
    let entry = match action {
        EditAction::Create if exists => {
            return Err(format!(
                "A {language} snippet named `{name}` exists; use action `change`."
            ));
        }
        EditAction::Change | EditAction::Delete if !exists => {
            return Err(format!(
                "There is no {language} user snippet named `{name}`."
            ));
        }
        EditAction::Delete => None,
        EditAction::Create | EditAction::Change => {
            let prefix = prefix
                .as_deref()
                .map(str::trim)
                .filter(|prefix| !prefix.is_empty())
                .ok_or("A snippet needs a `prefix`.")?;
            let body = body
                .as_deref()
                .filter(|body| !body.trim().is_empty())
                .ok_or("A snippet needs a `body`.")?;
            Some(SnippetEntry {
                prefix: prefix.to_owned(),
                body: body.to_owned(),
                description: description.clone().filter(|text| !text.trim().is_empty()),
            })
        }
    };
    let new = entry.as_ref().map_or_else(
        || String::from("deleted"),
        |entry| format!("prefix `{}`:\n{}", entry.prefix, entry.body),
    );
    Ok(row(
        "Snippet",
        format!("{name} ({language})"),
        exists.then(|| String::from("existing snippet")),
        new,
        Edit::Snippet(SnippetEdit {
            language: language.to_owned(),
            name: name.clone(),
            entry,
        }),
    ))
}

pub(super) fn skill(
    action: EditAction,
    name: &str,
    text: &str,
    ctx: &SetupContext,
) -> Result<PlannedChange, String> {
    let skills = &ctx.config.prompt_skills;
    let key = name.trim().to_ascii_lowercase();
    let original = match (action, skills.get(&key)) {
        (EditAction::Create, Some(_)) => {
            return Err(format!(
                "A skill named `{key}` exists; use action `change`."
            ));
        }
        (EditAction::Change, None) => return Err(format!("There is no skill named `{key}`.")),
        (_, existing) => existing.map(|text| (key.clone(), text.to_owned())),
    };
    let mut check: PromptSkills = skills.clone();
    check
        .save(
            name,
            text.to_owned(),
            original.as_ref().map(|(n, t)| (n.as_str(), t.as_str())),
        )
        .map_err(|err| err.to_string())?;
    Ok(row(
        "Chat skill",
        format!("/skill {key}"),
        original.as_ref().map(|(_, text)| text.clone()),
        text.to_owned(),
        Edit::Config(ConfigEdit::Skill {
            name: key,
            text: text.to_owned(),
            original,
        }),
    ))
}

pub(super) fn profile(
    request: &ChangeRequest,
    ctx: &SetupContext,
) -> Result<PlannedChange, String> {
    let ChangeRequest::AgentProfile {
        action,
        provider,
        id,
        label,
        active,
    } = request
    else {
        return Err(String::from("Not an account change."));
    };
    let label = label
        .as_deref()
        .map(str::trim)
        .filter(|label| !label.is_empty());
    if *action == EditAction::Create {
        let provider = provider
            .as_deref()
            .and_then(ProviderId::parse)
            .ok_or("A new account needs a known `provider` (claude, codex, cursor, …).")?;
        if !provider.supports_isolated_profiles() {
            return Err(format!(
                "{} keeps one sign-in; it has no separate accounts.",
                provider.display_name()
            ));
        }
        let label = label.ok_or("A new account needs a `label`.")?;
        return Ok(row(
            "Agent account",
            format!("{} account", provider.display_name()),
            None,
            format!("“{label}” (sign in afterwards in Settings → Providers)"),
            Edit::Profile(ProfileEdit::Create {
                provider,
                label: label.to_owned(),
            }),
        ));
    }
    let id = id.as_deref().ok_or("Changing an account needs its `id`.")?;
    let existing = ctx
        .profiles
        .profile_by_id(id)
        .filter(|profile| !profile.is_model_server())
        .ok_or_else(|| format!("There is no account `{id}`."))?;
    let make_active = active == &Some(true);
    if label.is_none() && !make_active {
        return Err(String::from(
            "An account change needs a new `label` or `active: true`.",
        ));
    }
    let mut new = Vec::new();
    if let Some(label) = label {
        new.push(format!("named “{label}”"));
    }
    if make_active {
        new.push(format!("active for {}", existing.provider.display_name()));
    }
    Ok(row(
        "Agent account",
        format!("{} account {id}", existing.provider.display_name()),
        Some(format!("“{}”", existing.label)),
        new.join(", "),
        Edit::Profile(ProfileEdit::Change {
            id: id.to_owned(),
            label: label.map(ToOwned::to_owned),
            make_active,
        }),
    ))
}

pub(super) fn task(request: &ChangeRequest, ctx: &SetupContext) -> Result<PlannedChange, String> {
    let ChangeRequest::Task {
        action,
        name,
        new_name,
        command,
        cwd,
    } = request
    else {
        return Err(String::from("Not a task change."));
    };
    let tasks = ctx.tasks()?;
    let same = |task: &&ProjectTask| task.name.trim().eq_ignore_ascii_case(name.trim());
    let existing = tasks.iter().find(same);
    let (replaces, task) = match (action, existing) {
        (EditAction::Create, Some(_)) => {
            return Err(format!(
                "A task named `{name}` exists; use action `change`."
            ));
        }
        (EditAction::Create, None) => (
            None,
            ProjectTask {
                name: name.trim().to_owned(),
                command: command.clone().ok_or("A new task needs a `command`.")?,
                cwd: None,
                env: std::collections::BTreeMap::new(),
            },
        ),
        (_, None) => return Err(format!("There is no task named `{name}`.")),
        (_, Some(existing)) => (Some(existing.name.clone()), existing.clone()),
    };
    let mut task = task;
    if let Some(new_name) = new_name {
        new_name.trim().clone_into(&mut task.name);
    }
    if let Some(command) = command {
        command.trim().clone_into(&mut task.command);
    }
    if let Some(cwd) = cwd {
        let cwd = cwd.trim();
        task.cwd = (!cwd.is_empty()).then(|| cwd.to_owned());
    }
    let mut next: Vec<ProjectTask> = tasks
        .iter()
        .filter(|known| Some(&known.name) != replaces.as_ref())
        .cloned()
        .collect();
    next.push(task.clone());
    validate_tasks(&next).map_err(|err| err.to_string())?;
    let describe = |task: &ProjectTask| {
        let cwd = task
            .cwd
            .as_deref()
            .map_or_else(String::new, |cwd| format!("\nin {cwd}"));
        format!("{}\n$ {}{cwd}", task.name, task.command)
    };
    Ok(row(
        "Task",
        task.name.clone(),
        existing.map(describe),
        describe(&task),
        Edit::Task(TaskEdit { replaces, task }),
    ))
}

pub(super) fn routine(
    request: &ChangeRequest,
    ctx: &SetupContext,
) -> Result<PlannedChange, String> {
    let ChangeRequest::Routine {
        action,
        id,
        name,
        prompt,
        schedule,
        folder,
        catch_up,
        agent,
    } = request
    else {
        return Err(String::from("Not a routine change."));
    };
    let routines = ctx.routines()?;
    let existing = match (action, id) {
        (EditAction::Create, _) => None,
        (_, Some(id)) => Some(
            routines
                .iter()
                .find(|routine| &routine.id == id)
                .ok_or_else(|| format!("There is no routine `{id}`."))?,
        ),
        (_, None) => return Err(String::from("Changing a routine needs its `id`.")),
    };
    let text = |value: &Option<String>, field: &str, old: Option<&String>| {
        value
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| old.cloned())
            .ok_or_else(|| format!("A new routine needs a `{field}`."))
    };
    let name = text(name, "name", existing.map(|r| &r.name))?;
    let prompt = text(prompt, "prompt", existing.map(|r| &r.prompt))?;
    let schedule = match (schedule, existing) {
        (Some(value), _) => parse_schedule(value, ctx.today)?,
        (None, Some(existing)) => existing.schedule.clone(),
        (None, None) => return Err(String::from("A new routine needs a `schedule`.")),
    };
    let folder = match folder.as_deref() {
        None => existing.map_or(RoutineFolder::Project, |r| r.folder),
        Some("project") => RoutineFolder::Project,
        Some("worktree") => RoutineFolder::Worktree,
        Some(other) => {
            return Err(format!(
                "Unknown `folder` `{other}`: use project or worktree."
            ));
        }
    };
    let provider = match (agent, existing) {
        (Some(agent), _) => routine_agent(agent, ctx)?,
        (None, Some(existing)) => existing.provider.clone(),
        (None, None) => default_agent(ctx),
    };
    let now = ctx.now_secs;
    let routine = Routine {
        id: existing.map_or_else(
            || new_routine_id(ctx.now_ms, routines.iter().map(|r| r.id.as_str())),
            |r| r.id.clone(),
        ),
        name,
        prompt,
        schedule,
        provider,
        folder,
        catch_up: catch_up.or(existing.map(|r| r.catch_up)).unwrap_or(true),
        paused: false,
        created_at: now,
        done_until: now,
        scheduled_runs: 0,
        history: Vec::new(),
    };
    let mut change = row(
        "Routine",
        routine.name.clone(),
        existing.map(|r| describe_routine(r, ctx)),
        describe_routine(&routine, ctx),
        Edit::Routine(Box::new(routine)),
    );
    change.note = Some(String::from(FULL_AUTO_NOTE));
    Ok(change)
}

pub(crate) fn describe_routine(routine: &Routine, ctx: &SetupContext) -> String {
    let agent = &routine.provider;
    let mut target = vec![agent.provider.display_name().to_owned()];
    if let Some(profile) = agent
        .profile_id
        .as_deref()
        .and_then(|id| ctx.profiles.profile_by_id(id))
    {
        target.push(profile.label.clone());
    }
    if let Some(model) = &agent.model {
        target.push(model.clone());
    }
    format!(
        "{}\nSchedule: {}\nWorks in: {}\nAgent: {}\nPrompt:\n{}",
        routine.name,
        routine.schedule.describe(ctx.twelve_hour),
        routine.folder.label(),
        target.join(" · "),
        routine.prompt
    )
}

fn default_agent(ctx: &SetupContext) -> PilotProvider {
    let provider = ctx.profiles.default_provider;
    PilotProvider {
        provider,
        profile_id: ctx.profiles.active_profile(provider).map(|p| p.id.clone()),
        model: None,
        thinking: None,
        priority: 0,
    }
}

fn routine_agent(agent: &Value, ctx: &SetupContext) -> Result<PilotProvider, String> {
    let field = |key: &str| agent.get(key).and_then(Value::as_str).map(str::trim);
    let provider = match field("provider") {
        Some(name) => {
            ProviderId::parse(name).ok_or_else(|| format!("Unknown provider `{name}`."))?
        }
        None => ctx.profiles.default_provider,
    };
    if !ctx.profiles.is_provider_enabled(provider) {
        return Err(format!(
            "{} is turned off in Settings → Providers.",
            provider.display_name()
        ));
    }
    let profile_id = match field("profile_id") {
        Some(id) => {
            ctx.profiles
                .profile_by_id(id)
                .filter(|profile| profile.provider == provider)
                .ok_or_else(|| {
                    format!("There is no {} account `{id}`.", provider.display_name())
                })?;
            Some(id.to_owned())
        }
        None => ctx.profiles.active_profile(provider).map(|p| p.id.clone()),
    };
    Ok(PilotProvider {
        provider,
        profile_id,
        model: field("model")
            .filter(|m| !m.is_empty())
            .map(ToOwned::to_owned),
        thinking: None,
        priority: 0,
    })
}

pub(super) fn pilot(key: &str, value: &Value, ctx: &SetupContext) -> Result<PlannedChange, String> {
    let current = ctx.pilot_settings()?;
    creso_pilot::agent_settings::change(&current, key, value)?;
    let old = creso_pilot::agent_settings::agent_view(&current)
        .get(key)
        .map(show);
    Ok(row(
        "Creso Pilot",
        key.to_owned(),
        old,
        show(value),
        Edit::Pilot {
            key: key.to_owned(),
            value: value.clone(),
        },
    ))
}
