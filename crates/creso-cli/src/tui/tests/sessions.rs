//! Events of several sessions: the chat, its subagents, and one that takes over.

use std::path::PathBuf;

use creso_agents::{
    AgentCommand, AgentEvent, AgentHub, AgentProfilesConfig, ConfigOption, ProviderId,
};
use creso_core::agent_delegation::AgentDelegationSettings;

use super::super::switch::{PendingSwitch, finish_ready_switch, handle_loop_agent_event};
use super::test_app;
use crate::delegation::CliDelegationHost;
use crate::switching::HandoffKind;

fn commands(local_id: u64, name: &str) -> AgentEvent {
    AgentEvent::CommandsUpdated {
        local_id,
        commands: vec![AgentCommand {
            name: name.to_owned(),
            description: String::new(),
            input_hint: None,
        }]
        .into(),
    }
}

fn model(local_id: u64, id: &str) -> AgentEvent {
    AgentEvent::ConfigOptionsUpdated {
        local_id,
        options: vec![ConfigOption {
            id: String::from("model"),
            category: None,
            label: String::from("Model"),
            current_value: id.to_owned(),
            choices: Vec::new(),
        }],
    }
}

#[test]
fn reports_only_reach_the_chat_they_belong_to() {
    let mut app = test_app();
    let mut hub = AgentHub::new();
    let profiles = AgentProfilesConfig::default();
    let mut delegation = CliDelegationHost::new(
        &mut hub,
        PathBuf::from("/tmp/project"),
        &profiles,
        AgentDelegationSettings::default(),
    );
    let mut local_id = 1;
    let mut pending = Some(PendingSwitch {
        new_id: 2,
        provider: ProviderId::Codex,
        profile_id: None,
        profile_label: String::from("default"),
        model: None,
        handoff: HandoffKind::Provider,
        events: Vec::new(),
    });
    let connected = AgentEvent::Connected {
        local_id: 2,
        remote_session_id: String::from("new"),
        account_label: None,
        models: Vec::new(),
        config_options: Vec::new(),
        supports_images: false,
        supports_steering: false,
        resume_failed: None,
    };
    app.start_turn();
    for event in [
        commands(1, "own"),
        model(1, "own"),
        // A subagent.
        commands(7, "child"),
        model(7, "child"),
        // The session that takes over reports before the answer ended.
        connected,
        commands(2, "new"),
        model(2, "new"),
        // An option it refused is no reason to give it up.
        AgentEvent::Error {
            local_id: 2,
            message: String::from("Failed to update option 'mode': no"),
        },
    ] {
        handle_loop_agent_event(&mut app, &mut delegation, local_id, &mut pending, &event);
        finish_ready_switch(&mut delegation, &mut local_id, &mut pending, &mut app);
    }
    let names = |app: &super::TuiApp| -> Vec<String> {
        let commands = app.agent_commands.iter();
        commands.map(|command| command.name.clone()).collect()
    };
    assert_eq!(local_id, 1);
    assert_eq!(names(&app), ["own"]);
    assert_eq!(app.settings.model_id(), Some("own"));

    let ended = AgentEvent::TurnCompleted {
        local_id: 1,
        stop_reason: None,
    };
    handle_loop_agent_event(&mut app, &mut delegation, local_id, &mut pending, &ended);
    finish_ready_switch(&mut delegation, &mut local_id, &mut pending, &mut app);
    assert_eq!(local_id, 2);
    assert_eq!(names(&app), ["new"]);
    assert_eq!(app.settings.model_id(), Some("new"));
}
