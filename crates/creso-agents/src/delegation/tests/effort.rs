//! The effort each agent starts with.

use creso_core::thinking::ThinkingLevel;

use super::host::FakeHost;
use super::{answer, complete, delegate, fail_child, project};
use crate::delegation::{DelegationHost as _, child_change, mirror_child_change};
use crate::{AgentEvent, ConfigOption, ConfigOptionChoice, ProviderId};

/// Sets the effort of the agent at `index`.
fn set_effort(host: &mut FakeHost, index: usize, option: &str, value: &str) {
    if let Some(target) = host.settings.targets.get_mut(index) {
        target.effort = Some(ThinkingLevel {
            option: option.into(),
            value: value.into(),
        });
    }
}

fn offered(id: &str, values: &[&str]) -> Vec<ConfigOption> {
    vec![ConfigOption {
        id: id.into(),
        category: None,
        label: String::new(),
        current_value: String::new(),
        choices: values
            .iter()
            .map(|value| ConfigOptionChoice {
                value: (*value).into(),
                label: String::new(),
            })
            .collect(),
    }]
}

/// Provider and start config of each started agent.
fn started(host: &FakeHost) -> Vec<(ProviderId, Vec<(&str, &str)>)> {
    host.spawned
        .iter()
        .map(|spec| {
            let config = spec.initial_config.iter();
            let config = config.map(|(id, value)| (id.as_str(), value.as_str()));
            (spec.provider, config.collect())
        })
        .collect()
}

/// The agent the card in the chat names.
fn card_agent(host: &FakeHost) -> Option<&str> {
    host.chat(project(), "chat")?
        .messages
        .iter()
        .flat_map(|message| &message.tool_calls)
        .find_map(|call| call.subagent.as_ref()?.agent.as_deref())
}

#[test]
fn a_run_and_its_retry_each_use_the_effort_of_their_agent() -> Result<(), String> {
    let mut host = FakeHost::new();
    set_effort(&mut host, 0, "reasoning_effort", "high");
    set_effort(&mut host, 1, "effort", "low");
    let reply = delegate(&mut host, "review", false)?;
    assert!(card_agent(&host).is_some_and(|agent| agent.ends_with(" · effort high")));
    assert!(fail_child(
        &mut host,
        project(),
        101,
        "Usage limit reached."
    ));
    assert!(answer(&reply).is_err(), "still running on the next agent");
    assert_eq!(
        started(&host),
        [
            (ProviderId::Codex, vec![("reasoning_effort", "high")]),
            (ProviderId::Claude, vec![("effort", "low")]),
        ]
    );
    assert!(card_agent(&host).is_some_and(|agent| agent.ends_with(" · effort low")));
    Ok(())
}

#[test]
fn an_effort_the_provider_does_not_offer_leaves_its_default() -> Result<(), String> {
    for (known, config) in [
        // Nothing reported yet: the CLI decides.
        (Vec::new(), vec![("reasoning_effort", "max")]),
        (offered("reasoning_effort", &["low", "high"]), Vec::new()),
        (offered("thinking", &["max"]), vec![("thinking", "max")]),
    ] {
        let mut host = FakeHost::new();
        set_effort(&mut host, 0, "reasoning_effort", "max");
        host.thought_options.insert(ProviderId::Codex, known);
        delegate(&mut host, "review", false)?;
        let named = card_agent(&host).is_some_and(|agent| agent.contains("effort max"));
        assert_eq!(named, !config.is_empty(), "{config:?}");
        assert_eq!(started(&host), [(ProviderId::Codex, config)]);
    }
    Ok(())
}

#[test]
fn the_card_names_only_an_effort_the_session_took() -> Result<(), String> {
    for (option, current, named) in [
        ("reasoning_effort", "high", true),
        ("reasoning_effort", "medium", false),
        ("mode", "high", false),
    ] {
        let mut host = FakeHost::new();
        set_effort(&mut host, 0, "reasoning_effort", "high");
        let reply = delegate(&mut host, "review", false)?;
        let mut config_options = offered(option, &["medium", "high"]);
        for option in &mut config_options {
            option.current_value = current.into();
        }
        let event = AgentEvent::Connected {
            local_id: 101,
            remote_session_id: String::new(),
            models: Vec::new(),
            config_options,
            account_label: None,
            supports_images: false,
            supports_steering: false,
            resume_failed: None,
        };
        let change = child_change(host.book(), &event).ok_or("no change")?;
        mirror_child_change(&mut host, project(), 101, &change);
        let on_card = card_agent(&host).is_some_and(|agent| agent.contains("effort"));
        assert_eq!(on_card, named, "{option} {current}");
        complete(&mut host, 101, "Done.");
        let result = answer(&reply)?;
        let agent = result.get("agent").and_then(|agent| agent.as_str());
        assert_eq!(agent, card_agent(&host), "{option} {current}");
    }
    Ok(())
}
