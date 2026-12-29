//! Another provider, account, or model for a chat.

use creso_agents::hub::SessionCommand;
use creso_agents::{AgentRunState, ChatMessageRole, ProviderId};

use super::{
    AccountSwitchOutcome, AgentRegistry, ChatStart, Stage, TestResult, connected, connected_with,
    finished, option, prompts, text,
};

#[test]
fn another_provider_gets_the_conversation_with_the_next_prompt() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Claude)?;
    let refused = stage.run(|cx| {
        AgentRegistry::switch_session_provider(&stage.project, id, ProviderId::Codex, cx).is_err()
    });
    assert!(refused, "the CLI is not known to be installed");

    stage.install(ProviderId::Codex)?;
    let switched = stage.run(|cx| {
        AgentRegistry::switch_session_provider(&stage.project, id, ProviderId::Codex, cx).is_ok()
    });
    assert!(switched);
    assert!(matches!(
        stage.agents.commands(id).as_slice(),
        [SessionCommand::Close]
    ));
    let dormant = stage.only_chat()?;
    let (provider, open) = stage.chat(dormant, |chat| (chat.provider, chat.hub_connected))?;
    assert_eq!((provider, open), (ProviderId::Codex, false));

    // The CLI state of the test knows no other CLI, and must not look for one.
    let live = stage.run(|cx| AgentRegistry::ensure_session_connected(&stage.project, dormant, cx));
    let spec = stage.agents.spec(live).ok_or("not started")?;
    assert_eq!(
        (spec.provider, spec.resume_remote_id),
        (ProviderId::Codex, None)
    );
    stage.enqueue(live, "go on")?;
    stage.say(connected(live))?;
    let commands = stage.agents.commands(live);
    let sent = prompts(&commands);
    let [handoff] = sent.as_slice() else {
        return Err(format!("not one prompt: {sent:?}").into());
    };
    assert!(
        handoff.contains("first") && handoff.contains("done"),
        "{handoff}"
    );
    assert!(handoff.contains("go on"));
    let last = stage.transcript(live)?.pop();
    assert_eq!(last, Some((ChatMessageRole::User, "go on".into())));

    // Only the first prompt carries the history.
    stage.say(finished(live))?;
    stage.run(|cx| AgentRegistry::dispatch_prompt_now(&stage.project, live, "more", &[], cx));
    stage.settle();
    assert_eq!(prompts(&stage.agents.commands(live)), ["more"]);
    Ok(())
}

#[test]
fn another_account_restarts_the_agent_without_the_old_session() -> TestResult {
    let mut work = None;
    let stage = Stage::with_profiles(|profiles, folder| {
        profiles.add_isolated_profile(ProviderId::Claude, "Home", folder)?;
        work = Some(profiles.add_isolated_profile(ProviderId::Claude, "Work", folder)?);
        Ok(())
    })?;
    let work = work.ok_or("no profile")?;
    let home = {
        let profiles = stage.profiles();
        let mut accounts = profiles.profiles_for(ProviderId::Claude).into_iter();
        accounts.find(|profile| profile.label == "Home").cloned()
    };
    let home = home.ok_or("no profile")?;
    let created = stage.run(|cx| {
        AgentRegistry::create_chat(
            &stage.project,
            ProviderId::Claude,
            Some(&home.id),
            ChatStart::default(),
            Some("first"),
            None,
            cx,
        )
    });
    let id = created.map_err(|err| format!("{err:?}"))?.local_id;
    stage.say(connected(id))?;
    let switch = |id| {
        let switched =
            stage.run(|cx| AgentRegistry::switch_chat_account(&stage.project, id, &work.id, cx));
        switched.map_err(|err| format!("{err:?}"))
    };
    assert!(switch(id).is_err(), "a running turn is not thrown away");

    stage.say(text(id, "done"))?;
    stage.say(finished(id))?;
    let AccountSwitchOutcome::Switched { live_id, label } = switch(id)? else {
        return Err("nothing switched".into());
    };
    assert_eq!(label, "Work");
    let spec = stage.agents.spec(live_id).ok_or("not started")?;
    assert_eq!(
        spec.profile.map(|profile| profile.id),
        Some(work.id.clone())
    );
    assert_eq!(spec.resume_remote_id, None);
    assert_eq!(stage.state(live_id)?, AgentRunState::Connecting);
    assert!(stage.chat(live_id, |chat| chat.needs_history_handoff)?);
    let active = {
        let profiles = stage.profiles();
        profiles.active_profile(ProviderId::Claude).cloned()
    };
    assert_eq!(active.map(|profile| profile.id), Some(work.id.clone()));

    // The same account again changes nothing.
    stage.say(connected(live_id))?;
    assert!(matches!(
        switch(live_id)?,
        AccountSwitchOutcome::Unchanged { .. }
    ));
    Ok(())
}

#[test]
fn a_picked_model_reaches_the_agent_and_new_chats() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.start(ProviderId::Codex, None)?;
    let models = option("model", "model", "small", &["small", "large"]);
    stage.say(connected_with(id, vec![models]))?;
    assert_eq!(
        stage
            .chat(id, |chat| chat.selected_model.clone())?
            .as_deref(),
        Some("small")
    );
    stage.run(|cx| {
        AgentRegistry::set_config_option(&stage.project, id, "model".into(), "large".into(), cx)
    })?;
    assert!(matches!(stage.agents.commands(id).as_slice(),
        [SessionCommand::SetConfigOption { option_id, value }] if option_id == "model" && value == "large"));
    assert_eq!(
        stage
            .chat(id, |chat| chat.selected_model.clone())?
            .as_deref(),
        Some("large")
    );
    let next = stage.start(ProviderId::Codex, None)?;
    let spec = stage.agents.spec(next).ok_or("not started")?;
    assert_eq!(spec.initial_model.as_deref(), Some("large"));
    Ok(())
}
