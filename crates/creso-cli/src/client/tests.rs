use std::time::Duration;

use creso_agents::{AgentRunState, ApprovalMode, ArchivedChat, ProviderId};
use creso_chats_client::connection::LineEnd;
use creso_chats_client::protocol::{
    Answer, Change, ChatAction, ChatChange, Command, Outcome, OwnStart, ProjectChange, StartChat,
};
use creso_chats_client::words::ChatError;

use super::testing::{
    CHAT, Rig, TestResult, allowed, assistant, decided, done, permission, plan, user,
};
use super::{ChatList, Delta, Event, GOES_ON_ALONE, Goal, Link, Switch, Wishes};
use crate::chat_settings::{ChatMode, ChatSettings, SettingChange};
use crate::link::LinkEvent;

fn settings(mode: Option<ChatMode>) -> ChatSettings {
    ChatSettings::new(ProviderId::Claude, mode, None, None)
}

fn started(rig: &Rig) -> Option<StartChat> {
    let commands = rig.commands().into_iter();
    let mut starts = commands.filter_map(|(_, command)| match command {
        Command::Start { chat, .. } => Some(chat),
        _ => None,
    });
    starts.next()
}

/// Everything but what the transcript had already.
fn news(rig: &mut Rig) -> Vec<Event> {
    let events = rig.view.take_events().into_iter();
    events
        .filter(|event| !matches!(event, Event::Said { old: true, .. }))
        .collect()
}

#[test]
fn what_is_typed_before_the_connection_is_sent_once_the_chat_is_there() -> TestResult {
    let mut rig = Rig::new(Goal::New, settings(Some(ChatMode::Auto)));
    rig.view.send(String::from("first"));
    rig.view.send(String::from("second"));
    assert!(!rig.view.is_settled());
    rig.connect();
    assert!(started(&rig).is_none(), "the chats are not loaded yet");
    rig.loads(false);
    let chat = started(&rig).ok_or("no chat was started")?;
    assert_eq!(chat.provider, ProviderId::Claude);
    assert_eq!(chat.own.approval, Some(ApprovalMode::Auto));
    // The manager goes away before replying to Start.
    rig.ends(LineEnd::Lost);
    rig.connect();
    rig.loads(false);
    rig.starts();
    assert_eq!(rig.sent(), ["first", "second"]);
    Ok(())
}

#[test]
fn messages_keep_their_order_and_are_echoed_once() {
    let mut rig = Rig::ready(ProviderId::Claude);
    news(&mut rig);
    rig.view.send(String::from("first"));
    rig.view.send(String::from("second"));
    assert_eq!(rig.sent(), ["first", "second"]);
    rig.says(vec![user(1, "first"), user(2, "other"), user(3, "second")]);
    let shown: Vec<_> = news(&mut rig)
        .into_iter()
        .filter(|event| matches!(event, Event::Echo(_) | Event::Said { .. }))
        .collect();
    let said = Event::Said {
        delta: Delta::User(String::from("other")),
        old: false,
    };
    let echo = |text: &str| Event::Echo(text.to_owned());
    assert_eq!(shown, [echo("first"), said, echo("second")]);
}

#[test]
fn continue_opens_the_chat_used_last_with_the_mode_it_has() -> TestResult {
    let mut rig = Rig::new(Goal::Latest, settings(None));
    rig.info.approval = Some(ApprovalMode::Auto);
    rig.info.title = String::from("Earlier");
    rig.connect();
    rig.loads(true);
    let asked = rig.commands().into_iter();
    let mut asked = asked.filter(|(_, command)| matches!(command, Command::LastUsed { .. }));
    let (number, _) = asked.next().ok_or("nobody asked for the last chat")?;
    let used = Answer::Used(vec![(CHAT.to_owned(), 5)]);
    rig.tell(Vec::new(), vec![done(number, used)]);
    assert!(news(&mut rig).contains(&Event::Chat {
        opened: Some(String::from("Earlier")),
        replaces: false,
    }));
    assert_eq!(rig.view.settings.mode(), ChatMode::Auto);
    let actions = rig.actions();
    assert_eq!(actions, [ChatAction::Connect], "its mode is not changed");
    Ok(())
}

#[test]
fn continue_without_a_chat_starts_one_and_says_so() -> TestResult {
    let mut rig = Rig::new(Goal::Latest, settings(None));
    rig.connect();
    rig.loads(false);
    let (number, _) = rig.commands().pop().ok_or("nobody asked")?;
    rig.tell(Vec::new(), vec![done(number, Answer::Used(Vec::new()))]);
    assert!(started(&rig).is_some());
    let told = |event: &Event| matches!(event, Event::Notice(text) if text.contains("a new one"));
    assert!(news(&mut rig).iter().any(told));
    Ok(())
}

#[test]
fn a_lost_manager_loses_no_message_and_sends_none_twice() {
    // What the next manager has of the two messages.
    for (saved, again) in [(0, &["one", "two"][..]), (1, &["two"]), (2, &[])] {
        let mut rig = Rig::ready(ProviderId::Claude);
        rig.says(vec![user(1, "one")]);
        rig.view.send(String::from("one"));
        rig.view.send(String::from("two"));
        rig.sent();
        rig.ends(LineEnd::Lost);
        assert_eq!(*rig.view.link(), Link::Again);
        assert_eq!(rig.attempts(), 2);
        rig.connect();
        rig.loads(true);
        assert_eq!(
            rig.sent(),
            [] as [&str; 0],
            "the transcript is not here yet"
        );
        let mut messages = vec![user(1, "one"), user(2, "one"), user(3, "two")];
        messages.truncate(1 + saved);
        rig.says(messages);
        assert_eq!(rig.sent(), again, "{saved} saved");
    }
}

/// The new manager refused it: it had not loaded the chat yet.
#[test]
fn a_message_typed_right_after_an_update_waits_for_the_new_manager() {
    let mut rig = Rig::ready(ProviderId::Claude);
    rig.says(vec![user(1, "one")]);
    rig.ends(LineEnd::HandedOver);
    rig.connect();
    rig.view.send(String::from("two"));
    assert_eq!(rig.sent(), [] as [&str; 0], "it has told nothing yet");
    rig.loads(true);
    rig.says(vec![user(1, "one")]);
    assert_eq!(rig.sent(), ["two"]);
}

#[test]
fn a_saved_line_confirms_only_one_of_two_identical_sends() {
    let mut rig = Rig::ready(ProviderId::Claude);
    rig.view.send("again".into());
    rig.view.send("again".into());
    rig.sent();
    rig.ends(LineEnd::Lost);
    rig.connect();
    rig.loads(true);
    rig.says(vec![user(1, "again")]);
    assert_eq!(rig.sent(), ["again"]);
}

#[test]
fn an_unconfirmed_send_never_follows_the_user_into_a_new_chat() {
    for switch_first in [true, false] {
        let mut rig = Rig::ready(ProviderId::Claude);
        rig.view.send("private".into());
        rig.sent();
        if switch_first {
            rig.view.new_chat();
        }
        rig.ends(LineEnd::Lost);
        if !switch_first {
            rig.view.new_chat();
        }
        assert_eq!(rig.view.unsure, []);
        assert!(news(&mut rig).contains(&Event::Returned("private".into())));
    }
}

#[test]
fn a_message_that_waited_in_the_lost_manager_is_not_sent_again() {
    let mut rig = Rig::ready(ProviderId::Claude);
    rig.view.send(String::from("one"));
    rig.ends(LineEnd::HandedOver);
    rig.info
        .prompt_queue
        .enqueue(String::from("one"), Vec::new());
    rig.connect();
    rig.loads(true);
    rig.says(Vec::new());
    assert_eq!(rig.sent(), [] as [&str; 0]);
    assert_eq!(rig.view.waiting().texts, ["one"]);
}

#[test]
fn nothing_moves_when_the_manager_starts_again() {
    let mut rig = Rig::ready(ProviderId::Claude);
    let transcript = || vec![user(1, "Go"), assistant(2, "Working")];
    rig.says(transcript());
    rig.works();
    rig.asks(vec![permission("p1", "List")]);
    news(&mut rig);
    rig.ends(LineEnd::HandedOver);
    assert!(rig.view.prompts.front().is_some(), "the question stays");
    rig.view
        .answer_permission(&permission("p1", "List"), String::from("allow_once"));
    assert!(
        rig.view.prompts.front().is_some(),
        "nobody hears the answer"
    );
    rig.connect();
    rig.loads(true);
    rig.says(transcript());
    let events = news(&mut rig);
    let harmless = |event: &Event| matches!(event, Event::Notice(_));
    assert!(events.iter().all(harmless), "{events:?}");
    assert!(rig.view.prompts.front().is_some());
}

#[test]
fn an_answer_that_was_lost_with_the_manager_is_told_once() {
    let mut rig = Rig::ready(ProviderId::Claude);
    rig.says(vec![user(1, "Go")]);
    rig.works();
    rig.ends(LineEnd::Lost);
    rig.rests_later();
    rig.connect();
    rig.loads(true);
    news(&mut rig);
    for told in [1, 0] {
        rig.says(vec![user(1, "Go")]);
        let events = news(&mut rig).into_iter();
        let errors = events.filter(|event| matches!(event, Event::Error(_)));
        assert_eq!(errors.count(), told);
    }
    assert!(rig.view.was_interrupted());
    rig.view.send(String::from("go on"));
    assert!(!rig.view.was_interrupted());
}

#[test]
fn an_update_is_announced_once_as_the_work_it_waits_for_changes() {
    let mut rig = Rig::ready(ProviderId::Claude);
    news(&mut rig);
    for (waiting, announce) in [(true, true), (true, false), (false, false), (true, true)] {
        rig.tell(vec![Change::NewVersion(waiting.then(Vec::new))], Vec::new());
        let notices = news(&mut rig)
            .into_iter()
            .filter(|e| matches!(e, Event::Notice(_)));
        assert_eq!(notices.count(), usize::from(announce));
    }
}

#[test]
fn a_program_that_has_to_be_updated_says_nothing_to_the_manager() {
    let mut rig = Rig::new(Goal::New, settings(None));
    rig.view.send(String::from("hello"));
    rig.ends(LineEnd::UpdateThisProgram(String::from("9.0.0")));
    assert_eq!(*rig.view.link(), Link::Down);
    assert_eq!(rig.attempts(), 1);
    let failed = |event: &Event| matches!(event, Event::Failed(why) if why.contains("9.0.0") && why.contains("cresocli update"));
    assert!(rig.view.take_events().iter().any(failed));
}

#[test]
fn a_manager_that_crashes_again_and_again_is_left_alone_until_the_next_message() {
    let mut rig = Rig::ready(ProviderId::Claude);
    for _ in 0..3 {
        rig.ends(LineEnd::Lost);
    }
    assert_eq!(*rig.view.link(), Link::Down);
    let attempts = rig.attempts();
    rig.view.send(String::from("again"));
    assert_eq!(rig.attempts(), attempts + 1);
    rig.connect();
    rig.loads(true);
    rig.says(Vec::new());
    assert_eq!(rig.sent(), ["again"]);
}

#[test]
fn a_request_answered_elsewhere_goes_away_and_the_next_one_comes() {
    let mut rig = Rig::ready(ProviderId::Claude);
    rig.asks(vec![permission("p1", "First"), permission("p2", "Second")]);
    news(&mut rig);
    rig.asks(vec![permission("p2", "Second")]);
    let events = news(&mut rig);
    let moved =
        |event: &Event| matches!(event, Event::Prompts(synced) if synced.closed && synced.front);
    assert!(events.iter().any(moved), "{events:?}");
}

#[test]
fn a_request_answered_here_does_not_come_back_unless_the_answer_failed() -> TestResult {
    let mut rig = Rig::ready(ProviderId::Claude);
    let request = permission("p1", "First");
    rig.asks(vec![request.clone()]);
    rig.view
        .answer_permission(&request, String::from("allow_once"));
    let (number, action) = rig.numbered_actions().pop().ok_or("no answer")?;
    assert_eq!(action, allowed("p1", "allow_once"));
    rig.change(|info| info.title = String::from("B"));
    assert!(rig.view.prompts.front().is_none());

    rig.answer(number, Outcome::Failed(String::from("broken")));
    assert!(rig.view.prompts.front().is_some());
    Ok(())
}

#[test]
fn stopping_denies_what_is_asked_and_drops_what_nobody_heard() {
    let mut rig = Rig::ready(ProviderId::Claude);
    rig.works();
    rig.change(|info| {
        info.pending_permission = Some(permission("p1", "First"));
        info.pending_plan = Some(plan("plan", "Plan"));
    });
    rig.view.cancel();
    assert_eq!(
        rig.actions(),
        [
            allowed("p1", "reject_once"),
            decided("plan", false),
            ChatAction::Stop
        ]
    );
}

#[test]
fn what_is_allowed_for_this_run_goes_with_each_message() {
    let wishes = Wishes {
        unasked: true,
        delegate: true,
        ..Wishes::default()
    };
    let mut rig = Rig::with_wishes(Goal::New, settings(Some(ChatMode::Ask)), wishes);
    rig.connect();
    rig.loads(false);
    let own = started(&rig).map(|chat| chat.own);
    assert_eq!(
        own,
        Some(OwnStart {
            approval: Some(ApprovalMode::Ask),
            delegates: Some(true),
            ..OwnStart::default()
        }),
        "the chat itself still asks"
    );
}

#[test]
fn what_was_allowed_without_asking_is_told_once_per_turn() {
    let mut rig = Rig::ready(ProviderId::Claude);
    let allows = |rig: &mut Rig, what: &str| {
        let mut unasked = rig.info.unasked.clone().unwrap_or_default();
        unasked.note(what);
        rig.change(|info| info.unasked = Some(unasked));
    };
    let told = |rig: &mut Rig| -> Vec<Event> {
        let events = rig.view.take_events().into_iter();
        let told = events.filter(|event| matches!(event, Event::Allowed(_)));
        told.collect()
    };
    let allowed = |what: &str| Event::Allowed(what.to_owned());
    rig.works();
    allows(&mut rig, "one");
    allows(&mut rig, "two");
    assert_eq!(told(&mut rig), [allowed("one"), allowed("two")]);
    rig.rests();
    assert_eq!(told(&mut rig), []);
    rig.change(|info| {
        info.unasked = None;
        info.turn_started_at = Some(std::time::Instant::now());
    });
    allows(&mut rig, "three");
    assert_eq!(told(&mut rig), [allowed("three")]);
}

#[test]
fn a_message_waits_for_the_effort_that_was_chosen_for_a_sleeping_chat() -> TestResult {
    let mut rig = Rig::ready(ProviderId::Codex);
    rig.change(|info| {
        info.hub_connected = false;
        info.run_state = AgentRunState::Idle;
    });
    rig.view.settings.set_effort("high")?;
    rig.view.send(String::from("hello"));
    assert_eq!(rig.actions(), [ChatAction::Connect]);
    rig.runs();
    assert_eq!(rig.sent(), ["hello"]);
    Ok(())
}

#[test]
fn a_switch_waits_for_the_running_answer_and_holds_messages_until_confirmed() -> TestResult {
    for outcome in ["accepted", "refused", "lost"] {
        let mut rig = Rig::ready(ProviderId::Claude);
        rig.works();
        let profile_id = String::from("work");
        rig.view.switch(Switch::Account(profile_id.clone()));
        rig.view.send(String::from("private"));
        assert_eq!(rig.actions(), []);
        rig.rests();
        let actions = rig.numbered_actions();
        let [(number, action)] = actions.as_slice() else {
            return Err(format!("expected only a switch, got {actions:?}").into());
        };
        assert_eq!(*action, ChatAction::SwitchAccount { profile_id });
        rig.view.send(String::from("more"));
        assert_eq!(rig.sent(), [] as [&str; 0]);
        match outcome {
            "accepted" => {
                rig.answer(*number, Outcome::Done(Answer::Nothing));
                assert_eq!(rig.sent(), ["private", "more"]);
                continue;
            }
            "refused" => rig.answer(*number, Outcome::Failed(String::from("gone"))),
            _ => {
                rig.ends(LineEnd::Lost);
                rig.connect();
                rig.loads(true);
            }
        }
        assert_eq!(rig.sent(), [] as [&str; 0], "{outcome}");
        let events = news(&mut rig);
        for text in ["private", "more"] {
            assert!(events.contains(&Event::Returned(text.into())), "{outcome}");
        }
    }
    Ok(())
}

#[test]
fn a_failed_or_superseded_restore_never_sends_to_the_previous_chat() -> TestResult {
    for leave in [false, true] {
        let mut rig = Rig::ready(ProviderId::Claude);
        let id = String::from("archived");
        rig.view.goal = Goal::Opening(id.clone());
        let restore = Command::Restore {
            project: rig.view.place.project.clone(),
            chat_id: id.clone(),
        };
        rig.view.request(restore, super::Asked::Restore(id));
        rig.view.send("private".into());
        let (number, _) = rig.commands().pop().ok_or("no restore")?;
        if leave {
            rig.view.new_chat();
            let current = rig.view.current;
            rig.answer(number, Outcome::Done(Answer::Nothing));
            assert_eq!(rig.view.current, current);
            assert!(!news(&mut rig).iter().any(|e| matches!(e, Event::Error(_))));
        } else {
            rig.answer(number, Outcome::Refused(ChatError::ChatGone));
        }
        assert_eq!(rig.sent(), [] as [&str; 0]);
        assert_eq!(rig.view.waiting().texts, [] as [&str; 0]);
    }
    Ok(())
}

#[test]
fn a_mode_reaches_only_this_chat() -> TestResult {
    let mut rig = Rig::ready(ProviderId::Codex);
    let changes = rig.view.settings.set_mode(ChatMode::FullAuto)?;
    assert_eq!(
        changes,
        [SettingChange::Approval(ApprovalMode::AutoApprove)]
    );
    rig.view.change(changes);
    let mode = ApprovalMode::AutoApprove;
    assert_eq!(rig.actions(), [ChatAction::OwnApproval { mode }]);
    assert_eq!(rig.view.settings.mode(), ChatMode::FullAuto);
    Ok(())
}

#[test]
fn the_mode_of_the_project_is_the_one_it_has_now() {
    let mut rig = Rig::new(Goal::Open(CHAT.to_owned()), settings(None));
    rig.connect();
    rig.loads(true);
    assert_eq!(rig.view.settings.mode(), ChatMode::Ask);
    let approval = |rig: &mut Rig, mode| {
        let change = ProjectChange::Approval(mode);
        let project = rig.view.place.project.clone();
        rig.tell(vec![Change::Project { project, change }], Vec::new());
        rig.view.settings.mode()
    };
    let now = approval(&mut rig, ApprovalMode::AutoApprove);
    assert_eq!(now, ChatMode::FullAuto, "changed in the editor");
    rig.change(|info| info.approval = Some(ApprovalMode::Auto));
    let now = approval(&mut rig, ApprovalMode::Ask);
    assert_eq!(now, ChatMode::Auto, "the chat has its own");
}

#[test]
fn new_chat_keeps_the_account_currently_in_use() -> TestResult {
    let mut rig = Rig::ready(ProviderId::Claude);
    rig.change(|chat| chat.profile_id = Some("work".into()));
    rig.view.new_chat();
    let start = started(&rig).ok_or("no new chat")?;
    assert_eq!(start.profile_id.as_deref(), Some("work"));
    Ok(())
}

#[test]
fn another_chat_returns_what_was_not_sent_and_archives_an_empty_one() {
    let mut rig = Rig::ready(ProviderId::Claude);
    rig.view.new_chat();
    let archived = |(_, command): &(u64, Command)| matches!(command, Command::Archive { chats, .. } if chats == &[CHAT]);
    let commands = rig.commands();
    assert!(commands.iter().any(archived), "{commands:?}");
    let replaced = Event::Chat {
        opened: None,
        replaces: true,
    };
    assert!(rig.view.take_events().contains(&replaced));

    let mut rig = Rig::ready(ProviderId::Claude);
    rig.view.send(String::from("hello"));
    rig.view.new_chat();
    assert!(!rig.commands().iter().any(archived), "it has a message");
}

#[test]
fn a_chat_archived_elsewhere_stays_on_the_screen() {
    let mut rig = Rig::ready(ProviderId::Claude);
    rig.view.send(String::from("Go"));
    rig.says(vec![user(1, "Go")]);
    news(&mut rig);
    let gone = creso_chats_client::protocol::Change::Project {
        project: rig.view.place.project.clone(),
        change: creso_chats_client::protocol::ProjectChange::Chats(Vec::new()),
    };
    rig.tell(vec![gone], Vec::new());
    let events = news(&mut rig);
    let told = |event: &Event| matches!(event, Event::Error(text) if text.contains("/archived"));
    assert!(events.iter().any(told), "{events:?}");
    rig.view.send(String::from("more"));
    assert!(news(&mut rig).contains(&Event::Returned(String::from("more"))));
}

#[test]
fn the_last_words_name_the_way_back() {
    let words = if GOES_ON_ALONE {
        ["keeps working", "waits for your answer"]
    } else {
        ["The agent stops, unless"; 2]
    };
    for (asks, words) in [false, true].into_iter().zip(words) {
        let mut rig = Rig::ready(ProviderId::Claude);
        rig.view.send(String::from("Go"));
        for (number, _) in rig.numbered_actions() {
            rig.answer(number, Outcome::Done(Answer::Nothing));
        }
        rig.says(vec![user(1, "Go")]);
        rig.works();
        if asks {
            rig.asks(vec![permission("p1", "List")]);
        }
        let attempt = rig.attempts();
        let said = rig.view.finish(|_| {
            let event = LinkEvent::Closed;
            Some(crate::link::LinkMessage { attempt, event })
        });
        let said = said.unwrap_or_default();
        assert!(said.contains(words), "{said}");
        assert!(said.contains("cresocli --continue"), "{said}");
        assert_eq!(rig.actions(), [], "the agent goes on");
    }
    // Nothing was written: there is nothing to go back to.
    let mut rig = Rig::ready(ProviderId::Claude);
    assert_eq!(rig.view.finish(|_: Duration| None), None);
}

#[test]
fn a_setting_the_agent_refused_shows_as_an_error_of_the_chat() {
    let mut rig = Rig::ready(ProviderId::Claude);
    news(&mut rig);
    let error = ChatError::Message(String::from("The network is down"));
    rig.change(|info| info.last_error = Some(error));
    assert_eq!(
        news(&mut rig),
        [Event::Error(String::from("The network is down"))]
    );
    let count = ChatChange::MessageCount(0);
    let count = rig.chat_change(count);
    rig.tell(vec![count], Vec::new());
    assert_eq!(news(&mut rig), [], "it is told once");
}

#[test]
fn open_and_archived_chats_are_listed_apart() -> TestResult {
    let mut rig = Rig::ready(ProviderId::Claude);
    rig.view.send(String::from("Go"));
    rig.says(vec![user(1, "Go")]);
    rig.commands();
    news(&mut rig);
    rig.view.list_chats(ChatList::Archived);
    let none = Event::Notice(String::from("This project has no archived chats."));
    assert_eq!(news(&mut rig), [none]);

    let old: ArchivedChat = serde_json::from_value(serde_json::json!({
        "id": "old",
        "provider": "codex",
        "profile_label": "",
        "title": "Old one",
        "title_locked": false,
        "model_id": null,
        "message_count": 2,
        "updated_at_secs": 1,
        "file": "",
    }))?;
    let archive = Change::Project {
        project: rig.view.place.project.clone(),
        change: ProjectChange::Archive(vec![old].into()),
    };
    rig.tell(vec![archive], Vec::new());
    news(&mut rig);
    let listed = |events: Vec<Event>| {
        let lists = events.into_iter().filter_map(|event| match event {
            Event::Chats(list, chats) => {
                Some((list, chats.into_iter().map(|chat| chat.id).collect()))
            }
            _ => None,
        });
        lists.collect::<Vec<(ChatList, Vec<String>)>>()
    };
    rig.view.list_chats(ChatList::Archived);
    let archived = (ChatList::Archived, vec![String::from("old")]);
    assert_eq!(listed(news(&mut rig)), [archived]);

    rig.view.list_chats(ChatList::Open);
    let (number, _) = rig.commands().pop().ok_or("nothing was asked")?;
    let used = Answer::Used(vec![(CHAT.to_owned(), 5)]);
    rig.answer(number, Outcome::Done(used));
    let open = (ChatList::Open, vec![CHAT.to_owned()]);
    assert_eq!(listed(news(&mut rig)), [open]);

    rig.view.offer(ChatList::Open, Vec::new());
    let told = |event: &Event| matches!(event, Event::Notice(text) if text.contains("/archived"));
    assert!(news(&mut rig).iter().any(told), "it names the archive");
    Ok(())
}

#[test]
fn the_chat_is_archived_and_another_one_starts() -> TestResult {
    for (outcome, is_archived) in [
        (Outcome::Done(Answer::Titles(vec!["Go".into()])), true),
        (Outcome::Done(Answer::Titles(Vec::new())), false),
        (Outcome::Refused(ChatError::ChatGone), false),
    ] {
        let mut rig = Rig::ready(ProviderId::Claude);
        rig.view.archive_chat();
        assert!(rig.commands().is_empty(), "it is empty");
        rig.view.send(String::from("Go"));
        let sends = rig.numbered_actions();
        rig.view.archive_chat();
        assert!(rig.commands().is_empty(), "a message is on its way");
        for (number, _) in sends {
            rig.answer(number, Outcome::Done(Answer::Nothing));
        }
        rig.says(vec![user(1, "Go")]);
        rig.works();
        rig.commands();
        rig.view.archive_chat();
        assert!(rig.commands().is_empty(), "the agent works");
        rig.rests();
        rig.change(|chat| chat.profile_id = Some("work".into()));
        rig.commands();
        news(&mut rig);

        rig.view.archive_chat();
        let (number, command) = rig.commands().pop().ok_or("nothing was asked")?;
        let expected = Command::Archive {
            project: rig.view.place.project.clone(),
            chats: vec![CHAT.to_owned()],
            unused_only: false,
        };
        assert_eq!(command, expected);
        if is_archived {
            let gone = Change::Project {
                project: rig.view.place.project.clone(),
                change: ProjectChange::Chats(Vec::new()),
            };
            rig.tell(vec![gone], Vec::new());
        }
        rig.answer(number, outcome);
        let events = news(&mut rig);
        let has_error = events.iter().any(|event| matches!(event, Event::Error(_)));
        assert_eq!(has_error, !is_archived, "{events:?}");
        let account = started(&rig).and_then(|chat| chat.profile_id);
        assert_eq!(account.as_deref(), is_archived.then_some("work"));
    }
    Ok(())
}
