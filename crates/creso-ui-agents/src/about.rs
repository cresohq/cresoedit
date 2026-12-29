//! What this editor tells the chat logic about itself, and what it does for the logic.

use std::collections::VecDeque;
use std::sync::Arc;

use creso_agents::AgentProfilesConfig;
use creso_chats_client::protocol::{
    EditorAnswer, EditorChange, EditorState, ForEditor, Question, SetupAnswer, ToLogic,
};
use creso_core::child_env::{is_private, is_same_name};
use creso_core::search_path::enriched_path;
use creso_kit::{App, BorrowAppContext as _, Global};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;
use creso_ui_shared::moving_folder;

use crate::editor::AgentHost;

/// The profiles kept to tell what the user changed after they were sent.
const KEPT_PROFILES: usize = 8;

/// What the logic was told.
#[derive(Default)]
pub(crate) struct Told {
    state: EditorState,
    /// The numbers of the last profiles that were sent.
    profiles: VecDeque<(u64, Arc<AgentProfilesConfig>)>,
    number: u64,
}

impl Global for Told {}

/// The environment of this program. Agents get it although another program starts them.
struct OwnEnvironment(Vec<(String, String)>);

impl Global for OwnEnvironment {}

/// The environment of this program, with the install folders in `PATH`. Blocks.
pub(crate) fn own_environment() -> Vec<(String, String)> {
    let variables = std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)));
    // The tokens and the `AppImage` belong to this start of the editor alone.
    let shared = |name: &str| !is_same_name(name, "PATH") && !is_private(name);
    let mut variables: Vec<_> = variables.filter(|(name, _)| shared(name)).collect();
    let path = enriched_path().to_string_lossy().into_owned();
    variables.push((String::from("PATH"), path));
    variables
}

/// Agents run in another program: from now on that one hears which environment they get.
pub(crate) fn share_environment(variables: Vec<(String, String)>, cx: &mut App) {
    cx.set_global(OwnEnvironment(variables));
}

fn state(cx: &App) -> EditorState {
    let mut state = AgentHost::get(cx).map_or_default(|host| (host.state)(cx));
    let told = &cx.global::<Told>().state;
    state.profiles = cx.try_global::<SharedAgentProfiles>().map(|shared| {
        let known = told.profiles.as_ref();
        let known = known.filter(|known| ***known == shared.config);
        known.map_or_else(|| Arc::new(shared.config.clone()), Arc::clone)
    });
    state.moving = moving_folder::current(cx);
    if let Some(own) = cx.try_global::<OwnEnvironment>() {
        state.environment.0.clone_from(&own.0);
        state.hosts = creso_ssh::registry::share_all();
    }
    state
}

/// The logic knows nothing any more: the next message tells it everything.
pub(crate) fn forget(cx: &mut App) {
    cx.set_global(Told::default());
}

/// What changed since the last call, for the logic.
pub(crate) fn changes(cx: &mut App) -> Option<ToLogic> {
    let now = state(cx);
    let told = cx.global_mut::<Told>();
    let mut changes = told.state.changes(&now);
    for change in &mut changes {
        if let EditorChange::Profiles(number, profiles) = change {
            told.number += 1;
            *number = told.number;
            if let Some(profiles) = profiles {
                told.profiles.push_back((told.number, Arc::clone(profiles)));
                if told.profiles.len() > KEPT_PROFILES {
                    told.profiles.pop_front();
                }
            }
        }
    }
    told.state = now;
    (!changes.is_empty()).then_some(ToLogic::Editor(changes))
}

/// Does something only an editor does.
pub(crate) fn for_editor(message: ForEditor, cx: &mut App) {
    match message {
        ForEditor::SaveProfiles { based_on, profiles } => save(based_on, &profiles, cx),
        ForEditor::TurnActivity { project, activity } => {
            if let Some(host) = AgentHost::get(cx) {
                (host.record_turn_activity)(activity, &project, cx);
            }
        }
        ForEditor::Ask { number, question } => ask(number, question, cx),
        ForEditor::Phone { number, call } => crate::phone::call(number, call, cx),
        ForEditor::PhoneSays { number, says } => crate::phone::says(number, says, cx),
    }
}

/// Saves the profiles of the logic, and keeps what the user changed meanwhile.
fn save(based_on: u64, theirs: &AgentProfilesConfig, cx: &mut App) {
    if !cx.has_global::<SharedAgentProfiles>() {
        return;
    }
    let ours = &cx.global::<SharedAgentProfiles>().config;
    let theirs = theirs.with_unknown_of(ours);
    let kept = cx.global::<Told>().profiles.iter();
    let base = kept.rev().find(|(number, _)| *number == based_on);
    let merged = match base {
        Some((_, base)) => AgentProfilesConfig::merge_three_way(base, ours, &theirs),
        None => theirs,
    };
    if merged != *ours {
        cx.update_global::<SharedAgentProfiles, _>(|shared, _| shared.persist(merged));
    }
}

fn ask(number: u64, question: Question, cx: &mut App) {
    let host = AgentHost::get(cx);
    match question {
        Question::RestoreFolder {
            project,
            folder,
            title,
        } => {
            let restore = host.and_then(|host| (host.restore_cwd)(&project, &folder, &title, cx));
            let work = cx.background_executor().spawn(async move {
                let missing = || tr!("agents.manager.folder_not_restorable").to_owned();
                restore.ok_or_else(missing)?.run(&folder)
            });
            cx.spawn(async move |cx| {
                let answer = EditorAnswer::Restored(work.await);
                cx.update(|cx| crate::chats::reply(number, answer, cx));
            })
            .detach();
        }
        Question::ChangedFiles { project, chat_id } => {
            let files = host.map(|host| (host.chat_file_changes)(&project, &chat_id, cx));
            cx.spawn(async move |cx| {
                let files = match files {
                    Some(files) => files.await,
                    None => Vec::new(),
                };
                let answer = EditorAnswer::ChangedFiles(files);
                cx.update(|cx| crate::chats::reply(number, answer, cx));
            })
            .detach();
        }
        Question::UnsavedFiles { project: _ } => {
            let files = host.map_or_default(|host| (host.unsaved_files)(cx));
            crate::chats::reply(number, EditorAnswer::UnsavedFiles(files), cx);
        }
        Question::Tool {
            caller,
            tool,
            arguments,
        } => {
            let answer = host.map(|host| (host.call_tool)(caller, tool, arguments, cx));
            cx.spawn(async move |cx| {
                let answer = match answer {
                    Some(answer) => answer.await,
                    None => Err(String::from("CresoEdit is still starting. Try again.")),
                };
                let answer = EditorAnswer::Tool(answer);
                cx.update(|cx| crate::chats::reply(number, answer, cx));
            })
            .detach();
        }
        Question::Setup { id, ask } => {
            let answer = host.map(|host| (host.setup)(id, ask, cx));
            cx.spawn(async move |cx| {
                let answer = match answer {
                    Some(answer) => answer.await,
                    None => SetupAnswer::NoWindow,
                };
                let answer = EditorAnswer::Setup(answer);
                cx.update(|cx| crate::chats::reply(number, answer, cx));
            })
            .detach();
        }
    }
}
