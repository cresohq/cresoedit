use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use creso_agents::{AgentProfilesConfig, AgentRunState, ProviderId};

use super::{Applied, ChatsCopy};
use crate::chat::{ChatInfo, InfoChange};
use crate::clock::Clock;
use crate::project::{AgentWork, HiddenWork, StatusCounts};
use crate::protocol::{
    Answer, Batch, Change, ChatAction, ChatChange, Outcome, ProjectChange, Reply, SendMode,
    StartChat,
};
use crate::words::ChatError;

const PROJECT: &str = "/project";

fn hear(copy: &mut ChatsCopy, number: u64, changes: Vec<Change>, replies: Vec<Reply>) -> Applied {
    copy.apply(Batch {
        number,
        first: number == 1,
        changes,
        replies,
    })
}

fn chat_change(change: ChatChange) -> Change {
    Change::Chat {
        project: PROJECT.into(),
        chat_id: "a".into(),
        change,
    }
}

fn info() -> ChatInfo {
    ChatInfo::new("a".into(), PROJECT.into(), ProviderId::Claude, "A".into())
}

#[test]
fn a_started_chat_that_is_gone_before_it_is_reported_does_not_stay() -> Result<(), String> {
    for reported in [true, false] {
        let mut copy = ChatsCopy::default();
        hear(&mut copy, 1, Vec::new(), Vec::new());
        let start = StartChat::new(ProviderId::Claude);
        let started = copy.start(PathBuf::from(PROJECT), start, "A".into());
        let (_, request) = started.map_err(|error| error.text())?;
        let new = chat_change(ChatChange::New(Box::new(info())));
        let changes = if reported { vec![new] } else { Vec::new() };
        let outcome = Outcome::from(Ok(Answer::Chat("a".into())));
        hear(&mut copy, 2, changes, vec![Reply { request, outcome }]);
        let project = copy.project(Path::new(PROJECT));
        let chats = project.map_or(0, |project| project.chats.len());
        assert_eq!(chats, usize::from(reported), "reported: {reported}");
    }
    Ok(())
}

#[test]
fn a_turn_ended_also_when_the_next_one_runs_already() {
    let first = Instant::now();
    let second = first + Duration::from_secs(5);
    let mut copy = ChatsCopy::default();
    let mut working = info();
    working.run_state = AgentRunState::Working;
    working.turn_started_at = Some(first);
    let new = chat_change(ChatChange::New(Box::new(working)));
    hear(&mut copy, 1, vec![new], Vec::new());
    let changes = [
        (InfoChange::Title("B".into()), false),
        (InfoChange::TurnStartedAt(Some(second)), true),
        (InfoChange::RunState(AgentRunState::Idle), true),
    ];
    for (number, (change, ended)) in (2..).zip(changes) {
        let name = format!("{change:?}");
        let change = chat_change(ChatChange::Info(vec![change]));
        let applied = hear(&mut copy, number, vec![change], Vec::new());
        let touched = applied.projects.get(Path::new(PROJECT));
        let has_ended = touched.is_some_and(|touched| !touched.ended.is_empty());
        assert_eq!(has_ended, ended, "{name}");
    }
}

#[test]
fn a_hidden_session_that_waits_for_a_wake_up_counts_until_then() {
    let ends = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
    let mut copy = ChatsCopy::default();
    let hidden = HiddenWork {
        counts: StatusCounts::default(),
        wakeups: vec![ends],
        goes_on: 0,
    };
    let change = Change::Project {
        project: PROJECT.into(),
        change: ProjectChange::Hidden(hidden),
    };
    hear(&mut copy, 1, vec![change], Vec::new());
    let project = copy.project(Path::new(PROJECT));
    let at = |now| {
        project.map(|project| {
            let counts = project.status_counts(&AgentProfilesConfig::default(), now);
            (counts.background, project.work(now))
        })
    };
    let before = ends - Duration::from_secs(1);
    assert_eq!(at(before), Some((1, AgentWork::Until(ends))));
    assert_eq!(at(ends), Some((0, AgentWork::None)));
}

#[test]
fn a_lost_connection_answers_nobody_and_keeps_the_chats() -> Result<(), ChatError> {
    let mut copy = ChatsCopy::default();
    let new = || chat_change(ChatChange::New(Box::new(info())));
    hear(&mut copy, 1, vec![new()], Vec::new());
    let key = copy.projects().find_map(|(_, project)| {
        let chat = project.chats.first()?;
        Some(chat.chat_key)
    });
    let key = key.ok_or(ChatError::ChatNotOpen)?;
    let send = ChatAction::Send {
        text: "Hello".into(),
        attachments: Vec::new(),
        mode: SendMode::Next,
        unasked: false,
    };
    let now = Clock {
        now: Instant::now(),
        time: SystemTime::now(),
    };
    let number = copy.act(key, send, now)?;
    assert!(
        copy.chat(key)
            .is_some_and(|(_, chat)| chat.run_state.is_busy())
    );

    // Its changes are here, but a crash could still lose them: nobody is told that it is done.
    let changes = InfoChange::RunState(AgentRunState::Working);
    let changes = vec![chat_change(ChatChange::Info(vec![changes]))];
    let outcome = Outcome::Taken;
    let request = number;
    let taken = hear(&mut copy, 2, changes, vec![Reply { request, outcome }]);
    assert_eq!(taken.replies, []);
    let chat = copy.chat(key).map(|(_, chat)| chat);
    assert!(chat.is_some_and(|chat| chat.confirmed.is_none()), "twice");

    let lost = copy.connection_lost(&ChatError::ManagerLost);
    assert_eq!(lost.replies, [(number, Err(ChatError::ManagerLost))]);
    assert_eq!(copy.take_outgoing().len(), 0);
    assert!(
        copy.chat(key)
            .is_some_and(|(_, chat)| !chat.run_state.is_busy())
    );

    // The new logic starts from nothing, and reads the project only afterwards.
    let first = Batch {
        number: 1,
        first: true,
        ..Batch::default()
    };
    copy.apply(first);
    assert!(copy.chat(key).is_none());
    hear(&mut copy, 2, vec![new()], Vec::new());
    assert!(copy.chat(key).is_some(), "the chat has a new key");
    Ok(())
}
