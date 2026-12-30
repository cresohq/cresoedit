//! Continuing unattended chats across provider, account, model, and config changes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use creso_agents::hub::{ScriptedAgents, SessionCommand};
use creso_agents::{
    AgentEvent, AgentHub, AgentProfilesConfig, ChatMessageRole, ConfigOption, ConfigOptionChoice,
    LocalSessionId, ProviderId,
};
use creso_chats_client::protocol::{Answer, Command, Env, UnattendedChat};

use super::client::{TestClient, TestResult};
use crate::agent_registry::{AgentRegistry, ChatFolders, normalize_workspace_path};
use crate::testing::TestHost;
use crate::words::ChatError;

struct PilotStage {
    host: TestHost,
    agents: ScriptedAgents,
    project: PathBuf,
    _folder: tempfile::TempDir,
}

impl PilotStage {
    fn with_profiles(
        adapt: impl FnOnce(&mut AgentProfilesConfig, &Path) -> TestResult,
    ) -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        let project = normalize_workspace_path(folder.path());
        let mut profiles = AgentProfilesConfig::default();
        let binary = std::env::current_exe()?;
        profiles
            .custom_binaries
            .insert(ProviderId::Claude, binary.clone());
        profiles.custom_binaries.insert(ProviderId::Codex, binary);
        adapt(&mut profiles, folder.path())?;
        let host = TestHost::with_profiles(Some(profiles));
        let (hub, agents) = AgentHub::scripted();
        let store = ChatFolders::inside(folder.path());
        host.update(|cx| AgentRegistry::init_with(hub, store, &[], cx));
        host.update(|cx| AgentRegistry::attach_window(&project, 1, cx));
        host.run_until_parked();
        Ok(Self {
            host,
            agents,
            project,
            _folder: folder,
        })
    }

    fn connect(&self) -> TestResult<TestClient> {
        let mut client = self.host.update(|cx| TestClient::new(cx));
        self.exchange(&mut client)?;
        Ok(client)
    }

    fn exchange(&self, client: &mut TestClient) -> TestResult {
        loop {
            self.host.run_until_parked();
            let batches = self.host.take_delivered();
            if batches.is_empty() {
                break;
            }
            for (id, batch) in batches {
                if id == client.id {
                    client.hear(&batch)?;
                    self.host.update(|cx| {
                        client.speak(cx)?;
                        client.read_all(cx)
                    })?;
                }
            }
        }
        self.host.update(|cx| client.check(cx))?;
        Ok(())
    }

    fn ask(
        &self,
        client: &TestClient,
        command: Command,
    ) -> TestResult<Option<Result<Answer, ChatError>>> {
        let (_, answer) = self.host.update(|cx| client.ask(command, cx))?;
        Ok(answer)
    }

    fn say(&self, event: AgentEvent) -> TestResult {
        self.agents.send(event)?;
        self.host.run_until_parked();
        Ok(())
    }

    fn local_id(&self, chat_id: &str) -> TestResult<LocalSessionId> {
        self.host
            .update(|cx| AgentRegistry::find_local_id_by_chat_id(&self.project, chat_id, cx))
            .ok_or_else(|| format!("chat {chat_id} missing").into())
    }

    /// Starts an unattended chat, runs one turn, and ends automation as Pilot does on turn end.
    fn start_and_finish_turn(
        &self,
        client: &TestClient,
        provider: ProviderId,
        profile_id: Option<String>,
        model: Option<String>,
        effort: Option<&str>,
    ) -> TestResult<String> {
        let initial_config = effort.map(|v| BTreeMap::from([(String::from("effort"), v.into())]));
        let chat = UnattendedChat {
            project: self.project.clone(),
            run_cwd: self.project.clone(),
            provider,
            profile_id,
            model: model.clone(),
            initial_config,
            prompt: String::from("Implement issue #793"),
            title: String::from("Pilot #793"),
            full_auto: true,
            env: Env(vec![(String::from("PILOT_SLOT"), String::from("1"))]),
        };
        let Some(Ok(Answer::Chat(chat_id))) = self.ask(client, Command::StartUnattended(chat))?
        else {
            return Err("StartUnattended did not return a chat id".into());
        };
        let id = self.local_id(&chat_id)?;
        let mut config_options = Vec::new();
        if let Some(model) = model {
            config_options.push(ConfigOption {
                id: String::from("model"),
                label: String::from("Model"),
                category: Some(String::from("model")),
                current_value: model.clone(),
                choices: vec![ConfigOptionChoice {
                    value: model.clone(),
                    label: model,
                }],
            });
        }
        if let Some(effort) = effort {
            config_options.push(ConfigOption {
                id: String::from("effort"),
                label: String::from("Effort"),
                category: Some(String::from("thought_level")),
                current_value: effort.to_owned(),
                choices: vec![ConfigOptionChoice {
                    value: effort.to_owned(),
                    label: effort.to_owned(),
                }],
            });
        }
        self.say(AgentEvent::Connected {
            local_id: id,
            remote_session_id: String::from("native-session-1"),
            models: Vec::new(),
            config_options,
            account_label: None,
            supports_images: true,
            supports_steering: true,
            resume_failed: None,
        })?;
        self.say(AgentEvent::TextDelta {
            local_id: id,
            delta: String::from("First provider progress"),
        })?;
        self.say(AgentEvent::TurnCompleted {
            local_id: id,
            stop_reason: Some(String::from("end_turn")),
        })?;
        self.host
            .update(|cx| AgentRegistry::stop_automation(&self.project, &chat_id, cx));
        self.host.run_until_parked();
        Ok(chat_id)
    }
}

fn sent_prompts(commands: &[SessionCommand]) -> Vec<&str> {
    commands
        .iter()
        .filter_map(|cmd| match cmd {
            SessionCommand::SendPrompt { prompt, .. } => Some(prompt.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn continue_unattended_switches_provider_in_place_with_history_handoff_and_explicit_options()
-> TestResult {
    let mut codex_work = None;
    let stage = PilotStage::with_profiles(|profiles, root| {
        codex_work = Some(profiles.add_isolated_profile(ProviderId::Codex, "Work", root)?);
        Ok(())
    })?;
    let codex_work = codex_work.ok_or("no codex profile")?;
    let mut client = stage.connect()?;
    let chat_id = stage.start_and_finish_turn(
        &client,
        ProviderId::Claude,
        None,
        Some(String::from("opus")),
        Some("high"),
    )?;

    let config = BTreeMap::from([(String::from("reasoning_effort"), String::from("medium"))]);
    let answer = stage.ask(
        &client,
        Command::ContinueUnattended {
            project: stage.project.clone(),
            chat_id: chat_id.clone(),
            provider: ProviderId::Codex,
            profile_id: Some(codex_work.id.clone()),
            model: Some(String::from("gpt-5.4")),
            initial_config: Some(config.clone()),
            prompt: String::from("Take over after usage limit"),
            env: Env(vec![(String::from("CRESO_PILOT_SLOT"), String::from("2"))]),
        },
    )?;
    assert_eq!(answer, Some(Ok(Answer::Nothing)));

    let live_id = stage.local_id(&chat_id)?;
    let spec = stage.agents.spec(live_id).ok_or("codex not spawned")?;
    assert_eq!(spec.provider, ProviderId::Codex);
    assert_eq!(spec.profile.map(|p| p.id), Some(codex_work.id));
    assert_eq!(spec.initial_model.as_deref(), Some("gpt-5.4"));
    assert_eq!(spec.initial_config, config);
    assert_eq!(spec.resume_remote_id, None, "must drop old remote session");
    assert!(
        spec.extra_env
            .iter()
            .any(|(k, v)| k == "CRESO_PILOT_SLOT" && v == "2")
    );

    stage.say(AgentEvent::Connected {
        local_id: live_id,
        remote_session_id: String::from("codex-thread-2"),
        models: Vec::new(),
        config_options: Vec::new(),
        account_label: None,
        supports_images: true,
        supports_steering: true,
        resume_failed: None,
    })?;
    let commands = stage.agents.commands(live_id);
    let prompts = sent_prompts(&commands);
    let [wire] = prompts.as_slice() else {
        return Err(format!("expected one prompt, got {prompts:?}").into());
    };
    assert!(
        wire.contains("Implement issue #793")
            && wire.contains("First provider progress")
            && wire.contains("Take over after usage limit"),
        "{wire}"
    );

    stage.exchange(&mut client)?;
    let (authors, system_notes) = stage.host.update(|cx| {
        let reg = cx.global::<AgentRegistry>();
        let session = reg
            .workspace(&stage.project)
            .and_then(|rt| rt.session_by_chat_id(&chat_id));
        let Some(session) = session else {
            return (Vec::new(), Vec::new());
        };
        let authors = session
            .messages
            .iter()
            .filter(|m| m.role == ChatMessageRole::Assistant)
            .map(|m| m.provider)
            .collect();
        let notes = session
            .messages
            .iter()
            .filter(|m| m.role == ChatMessageRole::System)
            .map(|m| m.text.clone())
            .collect();
        (authors, notes)
    });
    assert_eq!(authors, vec![Some(ProviderId::Claude)]);
    assert!(
        system_notes
            .iter()
            .any(|text| text == "Switched from Claude Code to Codex."),
        "{system_notes:?}"
    );
    Ok(())
}

#[test]
fn continue_unattended_switches_account_on_same_provider_in_place() -> TestResult {
    let mut home = None;
    let mut work = None;
    let stage = PilotStage::with_profiles(|profiles, root| {
        home = Some(profiles.add_isolated_profile(ProviderId::Claude, "Home", root)?);
        work = Some(profiles.add_isolated_profile(ProviderId::Claude, "Work", root)?);
        if let Some(home) = home.as_ref() {
            profiles.set_active_profile(ProviderId::Claude, &home.id)?;
        }
        Ok(())
    })?;
    let home = home.ok_or("no home profile")?;
    let work = work.ok_or("no work profile")?;
    let client = stage.connect()?;
    let chat_id = stage.start_and_finish_turn(
        &client,
        ProviderId::Claude,
        Some(home.id.clone()),
        Some(String::from("opus")),
        Some("high"),
    )?;

    let answer = stage.ask(
        &client,
        Command::ContinueUnattended {
            project: stage.project.clone(),
            chat_id: chat_id.clone(),
            provider: ProviderId::Claude,
            profile_id: Some(work.id.clone()),
            model: Some(String::from("sonnet")),
            initial_config: Some(BTreeMap::from([(
                String::from("effort"),
                String::from("low"),
            )])),
            prompt: String::from("Continue on Work account"),
            env: Env::default(),
        },
    )?;
    assert_eq!(answer, Some(Ok(Answer::Nothing)));

    let live_id = stage.local_id(&chat_id)?;
    let spec = stage.agents.spec(live_id).ok_or("claude not spawned")?;
    assert_eq!(spec.provider, ProviderId::Claude);
    assert_eq!(spec.profile.map(|p| p.id), Some(work.id));
    assert_eq!(spec.initial_model.as_deref(), Some("sonnet"));
    assert_eq!(
        spec.initial_config.get("effort").map(String::as_str),
        Some("low")
    );
    assert_eq!(
        spec.resume_remote_id, None,
        "account switch must drop old remote session"
    );

    stage.say(AgentEvent::Connected {
        local_id: live_id,
        remote_session_id: String::from("work-session-2"),
        models: Vec::new(),
        config_options: Vec::new(),
        account_label: None,
        supports_images: true,
        supports_steering: true,
        resume_failed: None,
    })?;
    let commands = stage.agents.commands(live_id);
    let prompts = sent_prompts(&commands);
    let [wire] = prompts.as_slice() else {
        return Err(format!("expected one prompt, got {prompts:?}").into());
    };
    assert!(
        wire.contains("First provider progress") && wire.contains("Continue on Work account"),
        "{wire}"
    );

    let (active_after, notes) = stage.host.update(|cx| {
        let active = cx
            .profiles()
            .and_then(|p| p.active_profile(ProviderId::Claude))
            .map(|p| p.id.clone());
        let notes = cx
            .global::<AgentRegistry>()
            .workspace(&stage.project)
            .and_then(|rt| rt.session_by_chat_id(&chat_id))
            .map_or_default(|s| {
                s.messages
                    .iter()
                    .filter(|m| m.role == ChatMessageRole::System)
                    .map(|m| m.text.clone())
                    .collect::<Vec<_>>()
            });
        (active, notes)
    });
    assert_eq!(
        active_after,
        Some(home.id),
        "Pilot switch must not change the workspace's active profile"
    );
    assert!(
        notes
            .iter()
            .any(|text| text == "Switched account from Home to Work."),
        "{notes:?}"
    );
    Ok(())
}

#[test]
fn continue_unattended_keeps_native_session_for_same_provider_and_account() -> TestResult {
    let stage = PilotStage::with_profiles(|_, _| Ok(()))?;
    let client = stage.connect()?;
    let chat_id = stage.start_and_finish_turn(
        &client,
        ProviderId::Claude,
        None,
        Some(String::from("opus")),
        Some("high"),
    )?;

    // Case 1: Only model and thinking level change on the same provider & account.
    let answer = stage.ask(
        &client,
        Command::ContinueUnattended {
            project: stage.project.clone(),
            chat_id: chat_id.clone(),
            provider: ProviderId::Claude,
            profile_id: None,
            model: Some(String::from("sonnet")),
            initial_config: Some(BTreeMap::from([(
                String::from("effort"),
                String::from("medium"),
            )])),
            prompt: String::from("Continue with sonnet/medium"),
            env: Env::default(),
        },
    )?;
    assert_eq!(answer, Some(Ok(Answer::Nothing)));

    let live_id = stage.local_id(&chat_id)?;
    let spec = stage.agents.spec(live_id).ok_or("claude not spawned")?;
    assert_eq!(spec.resume_remote_id.as_deref(), Some("native-session-1"));
    assert_eq!(spec.initial_model.as_deref(), Some("sonnet"));
    assert_eq!(
        spec.initial_config.get("effort").map(String::as_str),
        Some("medium")
    );

    stage.say(AgentEvent::Connected {
        local_id: live_id,
        remote_session_id: String::from("native-session-1"),
        models: Vec::new(),
        config_options: Vec::new(),
        account_label: None,
        supports_images: true,
        supports_steering: true,
        resume_failed: None,
    })?;
    let commands = stage.agents.commands(live_id);
    assert_eq!(
        sent_prompts(&commands),
        ["Continue with sonnet/medium"],
        "no history handoff when native session is kept"
    );

    let system_notes: Vec<String> = stage.host.update(|cx| {
        cx.global::<AgentRegistry>()
            .workspace(&stage.project)
            .and_then(|rt| rt.session_by_chat_id(&chat_id))
            .map_or_default(|s| {
                s.messages
                    .iter()
                    .filter(|m| m.role == ChatMessageRole::System)
                    .map(|m| m.text.clone())
                    .collect()
            })
    });
    assert!(
        system_notes.is_empty(),
        "no switch note for same provider/account: {system_notes:?}"
    );
    Ok(())
}

#[test]
fn unavailable_target_provider_leaves_existing_chat_untouched() -> TestResult {
    let stage = PilotStage::with_profiles(|profiles, _| {
        profiles.set_provider_enabled(ProviderId::Codex, false);
        Ok(())
    })?;
    let client = stage.connect()?;
    let chat_id = stage.start_and_finish_turn(
        &client,
        ProviderId::Claude,
        None,
        Some(String::from("opus")),
        Some("high"),
    )?;

    let answer = stage.ask(
        &client,
        Command::ContinueUnattended {
            project: stage.project.clone(),
            chat_id: chat_id.clone(),
            provider: ProviderId::Codex,
            profile_id: None,
            model: None,
            initial_config: None,
            prompt: String::from("Take over"),
            env: Env::default(),
        },
    )?;
    assert_eq!(
        answer,
        Some(Err(ChatError::AutomationProviderDisabled(
            ProviderId::Codex
        )))
    );

    let (provider, remote_id, needs_handoff) = stage.host.update(|cx| {
        cx.global::<AgentRegistry>()
            .workspace(&stage.project)
            .and_then(|rt| rt.session_by_chat_id(&chat_id))
            .map_or((ProviderId::Codex, None, true), |s| {
                (
                    s.provider,
                    s.remote_session_id.clone(),
                    s.needs_history_handoff,
                )
            })
    });
    assert_eq!(provider, ProviderId::Claude);
    assert_eq!(remote_id.as_deref(), Some("native-session-1"));
    assert!(!needs_handoff);
    Ok(())
}

#[test]
fn same_provider_fallback_to_default_model_and_config_clears_previous_overrides() -> TestResult {
    let stage = PilotStage::with_profiles(|_, _| Ok(()))?;
    let client = stage.connect()?;
    let chat_id = stage.start_and_finish_turn(
        &client,
        ProviderId::Claude,
        None,
        Some(String::from("opus")),
        Some("high"),
    )?;

    let answer = stage.ask(
        &client,
        Command::ContinueUnattended {
            project: stage.project.clone(),
            chat_id: chat_id.clone(),
            provider: ProviderId::Claude,
            profile_id: None,
            model: None,
            initial_config: None,
            prompt: String::from("Continue with provider defaults"),
            env: Env::default(),
        },
    )?;
    assert_eq!(answer, Some(Ok(Answer::Nothing)));

    let live_id = stage.local_id(&chat_id)?;
    let spec = stage.agents.spec(live_id).ok_or("claude not spawned")?;
    assert_eq!(spec.resume_remote_id.as_deref(), Some("native-session-1"));
    assert_eq!(spec.initial_model, None);
    assert!(spec.initial_config.is_empty(), "{:?}", spec.initial_config);
    Ok(())
}

#[test]
fn connected_interactive_chat_restarts_into_full_auto_and_switches_provider() -> TestResult {
    let stage = PilotStage::with_profiles(|_, _| Ok(()))?;
    let client = stage.connect()?;
    let created = stage.host.update(|cx| {
        AgentRegistry::create_chat(
            &stage.project,
            ProviderId::Claude,
            None,
            crate::agent_registry::ChatStart::default(),
            Some("hi"),
            None,
            cx,
        )
    })?;
    stage.say(AgentEvent::Connected {
        local_id: created.local_id,
        remote_session_id: String::from("interactive-session"),
        models: Vec::new(),
        config_options: Vec::new(),
        account_label: None,
        supports_images: true,
        supports_steering: true,
        resume_failed: None,
    })?;
    stage.say(AgentEvent::TextDelta {
        local_id: created.local_id,
        delta: String::from("earlier answer"),
    })?;
    stage.say(AgentEvent::TurnCompleted {
        local_id: created.local_id,
        stop_reason: Some(String::from("end_turn")),
    })?;
    let _ = stage.agents.commands(created.local_id);

    // Simulates a freshly restored archived chat: connected and idle in interactive mode.
    let answer = stage.ask(
        &client,
        Command::ContinueUnattended {
            project: stage.project.clone(),
            chat_id: created.chat_id.clone(),
            provider: ProviderId::Codex,
            profile_id: None,
            model: Some(String::from("gpt-5.4")),
            initial_config: None,
            prompt: String::from("Finish after restore"),
            env: Env::default(),
        },
    )?;
    assert_eq!(answer, Some(Ok(Answer::Nothing)));
    assert!(
        matches!(
            stage.agents.commands(created.local_id).as_slice(),
            [SessionCommand::Close]
        ),
        "old interactive CLI must be closed"
    );
    let live_id = stage.local_id(&created.chat_id)?;
    let spec = stage.agents.spec(live_id).ok_or("codex not spawned")?;
    assert_eq!(spec.provider, ProviderId::Codex);
    assert_eq!(spec.approval_mode, creso_agents::ApprovalMode::AutoApprove);
    assert_eq!(spec.resume_remote_id, None);
    Ok(())
}

#[test]
fn chat_with_running_background_task_reports_busy_on_continue() -> TestResult {
    let stage = PilotStage::with_profiles(|_, _| Ok(()))?;
    let client = stage.connect()?;
    let chat_id = stage.start_and_finish_turn(&client, ProviderId::Claude, None, None, None)?;
    let id = stage.local_id(&chat_id)?;
    stage.host.update(|cx| {
        AgentRegistry::with_session_mut(&stage.project, id, cx, |s| {
            s.background.apply_task(creso_agents::BackgroundTask {
                id: String::from("bg-1"),
                name: String::from("check"),
                kind: String::from("shell"),
                description: String::from("check"),
                can_stop: true,
                state: creso_agents::BackgroundTaskState::Running,
                output_file: None,
            });
        });
    });

    let answer = stage.ask(
        &client,
        Command::ContinueUnattended {
            project: stage.project.clone(),
            chat_id,
            provider: ProviderId::Codex,
            profile_id: None,
            model: None,
            initial_config: None,
            prompt: String::from("Take over"),
            env: Env::default(),
        },
    )?;
    assert_eq!(answer, Some(Err(ChatError::RunChatBusy)));
    Ok(())
}
