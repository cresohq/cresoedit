use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use creso_agents::hub::ScriptedAgents;
use creso_agents::{AgentEvent, AgentHub, AgentProfilesConfig, ProviderId};
use creso_chats_client::protocol::{ChatSettings, EditorChange};

use super::{AgentRegistry, ChatFolders, ChatStart, normalize_workspace_path};
use crate::clients::{self, ClientId};
use crate::testing::TestHost;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

struct Desk {
    host: TestHost,
    agents: ScriptedAgents,
    project: PathBuf,
    editor: ClientId,
    _folder: tempfile::TempDir,
}

impl Desk {
    fn new(prompt_suggestions: bool) -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        std::fs::create_dir(folder.path().join("project"))?;
        let project = normalize_workspace_path(folder.path()).join("project");
        let mut profiles = AgentProfilesConfig::default();
        let binary = std::env::current_exe()?;
        profiles
            .custom_binaries
            .insert(ProviderId::Claude, binary.clone());
        profiles.custom_binaries.insert(ProviderId::Codex, binary);
        let host = TestHost::with_profiles(Some(profiles));
        let (hub, agents) = AgentHub::scripted();
        let editor = host.update(|cx| {
            AgentRegistry::init_with(hub, ChatFolders::inside(folder.path()), &[], cx);
            AgentRegistry::attach_window(&project, 1, cx);
            clients::connect(cx)
        });
        host.run_until_parked();
        let desk = Self {
            host,
            agents,
            project,
            editor,
            _folder: folder,
        };
        desk.set_prompt_suggestions(prompt_suggestions);
        Ok(desk)
    }

    fn set_prompt_suggestions(&self, enabled: bool) {
        let settings = ChatSettings {
            prompt_suggestions: enabled,
            ..ChatSettings::default()
        };
        self.host
            .update(|cx| cx.editor_changed(self.editor, vec![EditorChange::Settings(settings)]));
        self.host.run_until_parked();
    }

    fn start_chat(&self, provider: ProviderId) -> Result<u64, Box<dyn Error>> {
        let created = self.host.update(|cx| {
            AgentRegistry::create_chat(
                &self.project,
                provider,
                None,
                ChatStart::default(),
                None,
                None,
                cx,
            )
        });
        self.host.run_until_parked();
        Ok(created.map_err(|err| format!("{err:?}"))?.local_id)
    }

    fn say(&self, event: AgentEvent) -> TestResult {
        self.agents.send(event)?;
        self.host.run_until_parked();
        Ok(())
    }

    fn connect(&self, local_id: u64, remote_id: &str) -> TestResult {
        self.say(AgentEvent::Connected {
            local_id,
            remote_session_id: remote_id.into(),
            models: Vec::new(),
            config_options: Vec::new(),
            account_label: None,
            supports_images: false,
            supports_steering: false,
            resume_failed: None,
        })
    }

    fn suggestion(&self, local_id: u64) -> Option<String> {
        self.host.update(|cx| {
            cx.global::<AgentRegistry>()
                .workspace(&self.project)?
                .session(local_id)?
                .prompt_suggestion
                .clone()
        })
    }
}

#[test]
fn setting_off_neither_requests_nor_accepts_suggestions() -> TestResult {
    let desk = Desk::new(false)?;
    let chat = desk.start_chat(ProviderId::Claude)?;
    let spec = desk.agents.spec(chat).ok_or("missing launch spec")?;
    assert!(!spec.prompt_suggestions);

    desk.connect(chat, "r1")?;
    desk.say(AgentEvent::TurnCompleted {
        local_id: chat,
        stop_reason: Some("end_turn".into()),
    })?;
    desk.say(AgentEvent::PromptSuggestionsUpdated {
        local_id: chat,
        suggestion: Some("ignored while off".into()),
    })?;
    assert_eq!(desk.suggestion(chat), None);
    Ok(())
}

#[test]
fn setting_on_scopes_suggestions_per_chat_rejects_late_ones_and_never_saves_them() -> TestResult {
    let desk = Desk::new(true)?;
    let claude_a = desk.start_chat(ProviderId::Claude)?;
    let claude_b = desk.start_chat(ProviderId::Claude)?;
    let codex = desk.start_chat(ProviderId::Codex)?;

    assert!(
        desk.agents
            .spec(claude_a)
            .is_some_and(|s| s.prompt_suggestions)
    );
    assert!(
        !desk
            .agents
            .spec(codex)
            .is_some_and(|s| s.prompt_suggestions)
    );

    desk.connect(claude_a, "ra")?;
    desk.connect(claude_b, "rb")?;

    // Finish a turn in both Claude chats and deliver distinct suggestions.
    for (id, text) in [(claude_a, "write step 2"), (claude_b, "add tests")] {
        desk.say(AgentEvent::TurnCompleted {
            local_id: id,
            stop_reason: Some("end_turn".into()),
        })?;
        desk.say(AgentEvent::PromptSuggestionsUpdated {
            local_id: id,
            suggestion: Some(text.into()),
        })?;
    }
    assert_eq!(desk.suggestion(claude_a).as_deref(), Some("write step 2"));
    assert_eq!(desk.suggestion(claude_b).as_deref(), Some("add tests"));

    // Sending a newer message in chat A clears A's suggestion, leaves B untouched, and drops any
    // late suggestion for A's earlier turn.
    let sent = desk.host.update(|cx| {
        AgentRegistry::dispatch_prompt_now(&desk.project, claude_a, "new question", &[], cx)
    });
    assert!(sent);
    desk.host.run_until_parked();
    assert_eq!(desk.suggestion(claude_a), None);
    assert_eq!(desk.suggestion(claude_b).as_deref(), Some("add tests"));

    desk.say(AgentEvent::PromptSuggestionsUpdated {
        local_id: claude_a,
        suggestion: Some("late from previous turn".into()),
    })?;
    assert_eq!(desk.suggestion(claude_a), None);

    // Turning the setting off clears open suggestions and parks idle Claude sessions.
    desk.set_prompt_suggestions(false);
    assert_eq!(desk.suggestion(claude_b), None);
    let b_connected = desk.host.update(|cx| {
        cx.global::<AgentRegistry>()
            .workspace(&desk.project)
            .and_then(|rt| rt.session(claude_b))
            .is_some_and(|s| s.hub_connected)
    });
    assert!(
        !b_connected,
        "idle Claude session should park when setting turns off"
    );
    Ok(())
}

impl Desk {
    fn is_connected(&self, local_id: u64) -> bool {
        self.host.update(|cx| {
            cx.global::<AgentRegistry>()
                .workspace(&self.project)
                .and_then(|rt| rt.session(local_id))
                .is_some_and(|s| s.hub_connected)
        })
    }

    fn take_turn(&self, local_id: u64) -> TestResult {
        let sent = self.host.update(|cx| {
            AgentRegistry::dispatch_prompt_now(&self.project, local_id, "go", &[], cx)
        });
        assert!(sent);
        self.say(AgentEvent::TurnCompleted {
            local_id,
            stop_reason: Some("end_turn".into()),
        })
    }
}

#[test]
fn an_agent_stays_for_its_suggestion_but_not_longer() -> TestResult {
    let desk = Desk::new(true)?;
    let park_idle = || {
        desk.host
            .update(|cx| AgentRegistry::park_idle_subprocesses(None, cx));
    };
    let chat = desk.start_chat(ProviderId::Claude)?;
    desk.connect(chat, "r-wait")?;
    desk.take_turn(chat)?;
    park_idle();
    assert!(desk.is_connected(chat), "its suggestion may still arrive");

    // The timer of the first turn ends half a second after the second turn.
    desk.host.advance_clock(Duration::from_millis(5500));
    assert!(desk.is_connected(chat));
    desk.take_turn(chat)?;
    desk.host.advance_clock(Duration::from_secs(1));
    assert!(
        desk.is_connected(chat),
        "parked by the timer of an older turn"
    );
    desk.say(AgentEvent::PromptSuggestionsUpdated {
        local_id: chat,
        suggestion: Some("next".into()),
    })?;
    park_idle();
    assert!(!desk.is_connected(chat), "nothing to wait for any more");
    assert_eq!(desk.suggestion(chat).as_deref(), Some("next"));

    // Without a suggestion the usual timer parks the agent.
    let silent = desk.start_chat(ProviderId::Claude)?;
    desk.connect(silent, "r-silent")?;
    desk.take_turn(silent)?;
    desk.host.advance_clock(Duration::from_secs(7));
    assert!(!desk.is_connected(silent));
    Ok(())
}

#[test]
fn title_update_does_not_early_park_while_waiting_for_suggestion() -> TestResult {
    let desk = Desk::new(true)?;
    let chat = desk.start_chat(ProviderId::Claude)?;
    desk.connect(chat, "r-title")?;
    let sent = desk.host.update(|cx| {
        AgentRegistry::dispatch_prompt_now(&desk.project, chat, "first turn", &[], cx)
    });
    assert!(sent);
    desk.host.run_until_parked();
    desk.say(AgentEvent::TurnCompleted {
        local_id: chat,
        stop_reason: Some("end_turn".into()),
    })?;
    desk.say(AgentEvent::TitleUpdated {
        local_id: chat,
        remote_session_id: "r-title".into(),
        title: "First turn".into(),
    })?;
    let still_connected = desk.host.update(|cx| {
        cx.global::<AgentRegistry>()
            .workspace(&desk.project)
            .and_then(|rt| rt.session(chat))
            .is_some_and(|s| s.hub_connected)
    });
    assert!(
        still_connected,
        "title update must not park Claude before its prompt suggestion arrives"
    );
    desk.say(AgentEvent::PromptSuggestionsUpdated {
        local_id: chat,
        suggestion: Some("implement it".into()),
    })?;
    assert_eq!(desk.suggestion(chat).as_deref(), Some("implement it"));
    Ok(())
}

#[test]
fn busy_session_restarts_with_updated_setting_before_next_prompt() -> TestResult {
    let desk = Desk::new(true)?;
    let chat = desk.start_chat(ProviderId::Claude)?;
    desk.connect(chat, "r-busy")?;
    let sent = desk
        .host
        .update(|cx| AgentRegistry::dispatch_prompt_now(&desk.project, chat, "turn 1", &[], cx));
    assert!(sent);
    desk.host.run_until_parked();

    // Turning the setting off mid-turn cannot park the active turn immediately.
    desk.set_prompt_suggestions(false);
    desk.say(AgentEvent::TurnCompleted {
        local_id: chat,
        stop_reason: Some("end_turn".into()),
    })?;

    // Reconnecting for the next prompt must restart with prompt_suggestions = false.
    let live = desk
        .host
        .update(|cx| AgentRegistry::ensure_session_connected(&desk.project, chat, cx));
    desk.host.run_until_parked();
    assert_ne!(live, chat, "session should restart to drop capability");
    let spec = desk.agents.spec(live).ok_or("missing reconnected spec")?;
    assert!(!spec.prompt_suggestions);
    Ok(())
}

#[test]
fn new_editor_connecting_with_setting_off_clears_open_suggestions() -> TestResult {
    let desk = Desk::new(true)?;
    let chat = desk.start_chat(ProviderId::Claude)?;
    desk.connect(chat, "r-ed")?;
    desk.say(AgentEvent::TurnCompleted {
        local_id: chat,
        stop_reason: Some("end_turn".into()),
    })?;
    desk.say(AgentEvent::PromptSuggestionsUpdated {
        local_id: chat,
        suggestion: Some("keep going".into()),
    })?;
    assert_eq!(desk.suggestion(chat).as_deref(), Some("keep going"));

    // First editor disconnects (settings remembered as last); a second connects with setting off.
    desk.host.update(|cx| {
        cx.editor_left(desk.editor);
        let editor2 = clients::connect(cx);
        cx.editor_changed(
            editor2,
            vec![EditorChange::Settings(ChatSettings {
                prompt_suggestions: false,
                ..ChatSettings::default()
            })],
        );
    });
    desk.host.run_until_parked();
    assert_eq!(desk.suggestion(chat), None);
    Ok(())
}
