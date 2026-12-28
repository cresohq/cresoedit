//! Live calls of the phone app: starts them with an agent of this computer, and makes the
//! project changes the user asks for in one.
//!
//! Unused means free: nothing exists here until a phone opens the first call.

use std::path::PathBuf;
use std::sync::Arc;

use creso_agents::{
    ALL_PROVIDERS, ApprovalMode, ProviderId, SessionAccess, SessionLaunchSpec,
    oneshot_low_effort_config,
};
use creso_kit::{App, Global};
use creso_live::{CallSetup, LiveCalls, ProjectPolicy, SpeechModel, refuse};
use creso_remote::{
    LiveCaller, LiveProblem, LiveProjectChange, LiveProjectReply, LiveStart, RemoteBridge,
    workspace_id_for_path,
};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

use crate::agent_registry::SharedCliState;
use crate::app_state;
use crate::speech_models::{DictationModel, SpeechModels};
use crate::whisper_recognizer::WhisperDictation;

struct LiveCallService(Arc<LiveCalls>);

impl Global for LiveCallService {}

/// The calls and the voice, made when somebody needs them first.
pub(crate) fn calls(cx: &mut App) -> Arc<LiveCalls> {
    if !cx.has_global::<LiveCallService>() {
        let calls = LiveCalls::default();
        calls.set_voice_speed(app_state::config(cx).voice_speed);
        cx.set_global(LiveCallService(Arc::new(calls)));
    }
    Arc::clone(&cx.global::<LiveCallService>().0)
}

/// Applies the speaking speed to a voice that is in use. A later one starts with it.
pub(crate) fn set_voice_speed(percent: u16, cx: &App) {
    if let Some(service) = cx.try_global::<LiveCallService>() {
        service.0.set_voice_speed(percent);
    }
}

/// Ends the running call. A reply that is read aloud here goes on.
pub(crate) fn end_call(cx: &App) {
    stop_with(LiveCalls::end_call, cx);
}

/// Ends the running call and reading aloud, and frees the voice.
pub(crate) fn free_voice(cx: &App) {
    stop_with(LiveCalls::stop, cx);
}

fn stop_with(stop: fn(&LiveCalls), cx: &App) {
    if let Some(service) = cx.try_global::<LiveCallService>() {
        let calls = Arc::clone(&service.0);
        // Waits for the voice program to end.
        cx.background_executor()
            .spawn(async move { stop(&calls) })
            .detach();
    }
}

/// Starts or resumes the call a phone asks for.
pub(crate) fn open(caller: LiveCaller, bridge: RemoteBridge, cx: &mut App) {
    let calls = calls(cx);
    let Some(caller) = calls.resume(caller) else {
        return;
    };
    let phone = caller.outgoing.clone();
    if calls.is_busy() {
        return refuse(
            &phone,
            LiveProblem::Busy,
            tr!("remote.live_call.another_device_is_in_a_call"),
        );
    }
    let Some((agent_name, agent)) = agent_for(&caller.start, cx) else {
        let message = tr!("remote.live_call.this_agent_is_not_installed_or");
        return refuse(&phone, LiveProblem::Agent, message);
    };
    let probed = SpeechModels::ensure_probed(cx);
    cx.spawn(async move |cx| {
        probed.await;
        let speech_model = cx.update(speech_model);
        cx.background_executor()
            .spawn(async move {
                let Some(voice_program) = creso_live::voice_program() else {
                    let message = tr!("remote.live_call.this_version_has_no_voice_for");
                    return refuse(&phone, LiveProblem::NoVoice, message);
                };
                let Some(voice_files) = creso_speech::installed_voice_model() else {
                    let message = tr!("remote.live_call.download_the_voice_in_settings");
                    return refuse(&phone, LiveProblem::NoVoiceModel, message);
                };
                calls.start(
                    caller,
                    CallSetup {
                        bridge,
                        agent,
                        agent_name,
                        voice_program,
                        voice_files,
                        speech_model,
                    },
                );
            })
            .await;
    })
    .detach();
}

/// The Whisper model dictation uses, with the vocabulary of the settings. Without one, the phone
/// recognizes speech alone.
fn speech_model(cx: &mut App) -> Option<SpeechModel> {
    let config = app_state::config(cx);
    let vocabulary = config.speech_vocabulary.as_slice().into();
    let model = cx
        .global::<SpeechModels>()
        .dictation_model(&config.speech_model);
    let DictationModel::Ready(id) = model else {
        return None;
    };
    Some(SpeechModel {
        transcriber: WhisperDictation::transcriber(
            creso_speech::model_path(creso_speech::model_spec(id)?),
            cx,
        ),
        vocabulary,
    })
}

/// Asked first when the phone chose no agent: they answered fastest in measured calls.
const QUICK_PROVIDERS: [ProviderId; 3] =
    [ProviderId::Claude, ProviderId::Cursor, ProviderId::Codex];

/// The agent the phone chose, or else the first one that is installed, with its display name.
fn agent_for(start: &LiveStart, cx: &App) -> Option<(String, SessionLaunchSpec)> {
    let profiles = &cx.try_global::<SharedAgentProfiles>()?.config;
    let binary_of = |provider: ProviderId| {
        profiles
            .is_provider_enabled(provider)
            .then(|| SharedCliState::resolve_binary(provider, profiles, cx))
            .flatten()
    };
    let (provider, binary) = match start.provider {
        Some(provider) => (provider, binary_of(provider)?),
        None => QUICK_PROVIDERS
            .into_iter()
            .chain(ALL_PROVIDERS)
            .find_map(|provider| Some((provider, binary_of(provider)?)))?,
    };
    let profile = start
        .profile_id
        .as_deref()
        .and_then(|id| profiles.profile_by_id(id))
        .filter(|profile| profile.provider == provider)
        .or_else(|| profiles.active_profile(provider))
        .cloned();
    let cwd = creso_core::paths::app_data_dir().join("live");
    let extra_env = crate::environments::agent_launch_env(cx, &cwd, &[]);
    let spec = SessionLaunchSpec {
        provider,
        binary,
        profile,
        cwd,
        resume_remote_id: None,
        initial_model: start.model.clone(),
        initial_config: oneshot_low_effort_config(std::collections::BTreeMap::new()),
        approval_mode: ApprovalMode::Ask,
        codex_network_access: false,
        oneshot_text: false,
        access: SessionAccess::Interactive,
        extra_env,
        restore_cwd: None,
        mcp_servers: Vec::new(),
        system_instructions: None,
    };
    Some((provider.display_name().to_owned(), spec))
}

/// Makes a project available or creates one, when the settings allow it.
pub(crate) fn change_project(change: LiveProjectChange, reply: LiveProjectReply, cx: &App) {
    let remote = &app_state::config(cx).remote;
    let policy = ProjectPolicy {
        allowed: remote.live_project_changes,
        folder: remote.live_projects_folder.clone(),
    };
    let saved: Vec<PathBuf> = app_state::project_store(cx)
        .sorted_projects()
        .into_iter()
        .map(|project| project.root_path.clone())
        .collect();
    cx.spawn(async move |cx| {
        let changed = cx
            .background_executor()
            .spawn(async move {
                let path = match change {
                    LiveProjectChange::Create { name } => {
                        creso_live::create_project(&policy, &name)?
                    }
                    LiveProjectChange::MakeAvailable { path } => {
                        creso_live::project_to_add(&policy, &path, &saved)?
                    }
                };
                let id = workspace_id_for_path(&path);
                Ok::<_, creso_live::ProjectProblem>((path, id))
            })
            .await;
        match changed {
            Ok((path, id)) => {
                cx.update(|cx| app_state::add_remote_project(&path, cx));
                reply.respond(Ok(id));
            }
            Err(problem) => reply.respond(Err(problem.to_string())),
        }
    })
    .detach();
}
