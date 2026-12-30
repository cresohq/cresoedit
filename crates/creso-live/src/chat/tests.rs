use std::time::{Duration, Instant};

use creso_remote::{ChatDetailDto, LiveAnswer};

use super::{Activity, Chat, ChatEvent, answer};
use crate::test_desk::{Desk, Failure, PROJECT, asks, chat, uses};

/// Follows chat "a" of a desktop.
struct Scene {
    desk: Desk,
    chat: Chat,
    now: Instant,
}

impl Scene {
    fn new() -> Result<Self, Failure> {
        Ok(Self {
            desk: Desk::new()?,
            chat: Chat::new(PROJECT.to_owned(), String::from("a"), String::from("call")),
            now: Instant::now(),
        })
    }

    /// What happened when the chat looks like this now.
    fn shows(&mut self, chat: ChatDetailDto) -> Result<Vec<ChatEvent>, Failure> {
        self.desk.set_chats(&[chat])?;
        Ok(self.look())
    }

    fn look(&mut self) -> Vec<ChatEvent> {
        self.chat.look(&self.desk.bridge, self.now)
    }
}

fn text(text: &str) -> ChatEvent {
    ChatEvent::Text(text.to_owned())
}

fn message(text: &str) -> ChatEvent {
    ChatEvent::Message(text.to_owned())
}

const DONE: ChatEvent = ChatEvent::Ended { error: None };

#[test]
fn a_turn_is_told_as_it_happens() -> Result<(), Failure> {
    let mut scene = Scene::new()?;
    let before = [("User", "Hi"), ("Assistant", "Old answer")];
    let with = |more: &[(&'static str, &'static str)]| [before.as_slice(), more].concat();
    let joined = scene.shows(chat("a", "idle", &before)?)?;
    assert_eq!(joined, [ChatEvent::Joined { working: false }]);
    assert_eq!(scene.shows(chat("a", "idle", &before)?)?, []);

    let asked = scene.shows(chat("a", "working", &with(&[("User", " Fix it ")]))?)?;
    assert_eq!(asked, [message("Fix it"), ChatEvent::Working]);
    let turn = |reply, tools: &[&str]| {
        let messages = with(&[("User", "Fix it"), ("Assistant", reply)]);
        uses(chat("a", "working", &messages)?, tools)
    };
    assert_eq!(scene.shows(turn("I look", &[])?)?, [text("I look")]);
    assert_eq!(
        scene.shows(turn("I look at it.\n\nNow", &["Read", "Bash"])?)?,
        [
            text(" at it.\n\n"),
            ChatEvent::Tool(Activity::Running),
            text("Now")
        ],
        "between two looks"
    );
    let end = with(&[
        ("User", "Fix it"),
        ("Assistant", "I look at it.\n\nNow it works."),
    ]);
    let end = uses(chat("a", "idle", &end)?, &["Read", "Bash"])?;
    assert_eq!(scene.shows(end)?, [text(" it works."), DONE]);
    Ok(())
}

#[test]
fn a_whole_turn_between_two_looks_is_not_missed() -> Result<(), Failure> {
    let mut scene = Scene::new()?;
    scene.shows(chat("a", "idle", &[])?)?;
    let quick = chat("a", "idle", &[("User", "Hi"), ("Assistant", "Hello")])?;
    assert_eq!(
        scene.shows(quick)?,
        [message("Hi"), ChatEvent::Working, text("Hello"), DONE]
    );
    Ok(())
}

#[test]
fn a_call_that_joins_the_work_hears_only_what_comes() -> Result<(), Failure> {
    let mut scene = Scene::new()?;
    let turn = |state, reply| {
        let chat = chat("a", state, &[("User", "Fix it"), ("Assistant", reply)])?;
        uses(chat, &["Edit"])
    };
    let joined = scene.shows(turn("working", "I look.\n\nIt")?)?;
    assert_eq!(joined, [ChatEvent::Joined { working: true }]);
    assert_eq!(
        scene.shows(turn("idle", "I look.\n\nIt works.")?)?,
        [text("It works."), DONE],
        "the paragraph is whole"
    );
    Ok(())
}

#[test]
fn joining_or_seeing_a_tool_does_not_split_fenced_code() -> Result<(), Failure> {
    for fence in ["```", "~~~"] {
        let mut scene = Scene::new()?;
        let code = format!("{fence}rust\nlet a = 1;\n\nlet b = 2;");
        let before = format!("Checking.\n\n{code}");
        let after = format!("{before}\n{fence}\nDone.");
        let turn = |reply: &str, state| chat("a", state, &[("Assistant", reply)]);
        scene.shows(turn(&before, "working")?)?;
        let done = uses(turn(&after, "idle")?, &["Read"])?;
        assert_eq!(
            scene.shows(done)?,
            [
                text(&format!("{code}\n{fence}\nDone.")),
                ChatEvent::Tool(Activity::Reading),
                DONE
            ]
        );
    }
    Ok(())
}

#[test]
fn an_error_is_told_once_and_not_the_one_from_before() -> Result<(), Failure> {
    let mut scene = Scene::new()?;
    let failed = |error: &str, messages: &[(&str, &str)]| -> Result<_, Failure> {
        let mut chat = chat("a", "error", messages)?;
        chat.summary.last_error = Some(error.to_owned());
        Ok(chat)
    };
    let joined = scene.shows(failed("quota", &[("User", "Hi")])?)?;
    assert_eq!(joined, [ChatEvent::Joined { working: false }]);
    assert_eq!(scene.shows(failed("quota", &[("User", "Hi")])?)?, []);
    let ended = |error: &str| ChatEvent::Ended {
        error: Some(error.to_owned()),
    };
    let again = failed("quota", &[("User", "Hi"), ("User", "Again")])?;
    assert_eq!(scene.shows(again)?, [message("Again"), ended("quota")]);
    let other = failed("signed out", &[("User", "Hi"), ("User", "Again")])?;
    assert_eq!(scene.shows(other)?, [ended("signed out")]);
    Ok(())
}

#[test]
fn a_chat_that_went_back_is_followed_from_there() -> Result<(), Failure> {
    let mut scene = Scene::new()?;
    let long = [
        ("User", "1"),
        ("Assistant", "2"),
        ("User", "3"),
        ("Assistant", "4"),
    ];
    scene.shows(chat("a", "idle", &long)?)?;
    let (short, _) = long.split_at(1);
    assert_eq!(scene.shows(chat("a", "idle", short)?)?, []);
    let next = [("User", "1"), ("User", "New")];
    assert_eq!(scene.shows(chat("a", "idle", &next)?)?, [message("New")]);
    Ok(())
}

#[test]
fn a_chat_counts_as_gone_only_after_a_while() -> Result<(), Failure> {
    let mut scene = Scene::new()?;
    scene.shows(chat("a", "idle", &[])?)?;
    assert_eq!(scene.shows(chat("b", "idle", &[])?)?, []);
    scene.now += Duration::from_secs(2);
    assert_eq!(scene.look(), []);
    assert_eq!(scene.shows(chat("a", "idle", &[])?)?, []);
    assert_eq!(scene.shows(chat("b", "idle", &[])?)?, []);
    scene.now += Duration::from_secs(4);
    assert_eq!(scene.look(), [ChatEvent::Gone]);

    // The whole project is away while its program changes to a new version.
    scene.shows(chat("a", "idle", &[])?)?;
    scene
        .desk
        .bridge
        .sync_workspaces(std::collections::BTreeMap::new());
    scene.look();
    scene.now += Duration::from_secs(10);
    assert_eq!(scene.look(), []);
    scene.now += Duration::from_secs(15);
    assert_eq!(scene.look(), [ChatEvent::Gone]);
    Ok(())
}

fn waits(command: &str) -> Result<ChatDetailDto, Failure> {
    asks(chat("a", "waiting_for_approval", &[])?, command)
}

#[test]
fn an_answer_reaches_only_the_request_the_user_heard() -> Result<(), Failure> {
    let mut scene = Scene::new()?;
    let told = scene.shows(waits("cargo test")?)?;
    let [_, ChatEvent::Request(asked)] = told.as_slice() else {
        return Err(format!("{told:?}").into());
    };
    assert_eq!(asked.answer, LiveAnswer::Voice);

    // Another command with the same ID in the meantime.
    let told = scene.shows(waits("cargo build")?)?;
    let [ChatEvent::RequestGone(old), ChatEvent::Request(new)] = told.as_slice() else {
        return Err(format!("{told:?}").into());
    };
    assert_eq!((old, new.detail.as_str()), (&asked.id, "cargo build"));
    assert_ne!(asked.id, new.id);
    let bridge = scene.desk.bridge.clone();
    assert!(answer(&bridge, asked, true).is_none());
    scene.shows(waits("cargo test")?)?;
    bridge.set_allow_approvals(false);
    assert!(answer(&bridge, asked, true).is_none());
    assert!(
        matches!(scene.look().last(), Some(ChatEvent::Request(r)) if r.answer == LiveAnswer::Computer)
    );
    bridge.set_allow_approvals(true);
    assert!(
        matches!(scene.look().last(), Some(ChatEvent::Request(r)) if r.answer == LiveAnswer::Voice)
    );
    let response = answer(&bridge, asked, false).ok_or("rejection not sent")?;
    assert_eq!(response.recv_blocking()?, Ok(()));

    let told = scene.shows(waits("git push")?)?;
    let [_, ChatEvent::Request(risky)] = told.as_slice() else {
        return Err(format!("{told:?}").into());
    };
    assert_eq!(risky.answer, LiveAnswer::Tap);
    assert!(answer(&bridge, risky, true).is_none());
    let done = scene.shows(chat("a", "idle", &[])?)?;
    assert_eq!(done, [DONE, ChatEvent::RequestGone(risky.id.clone())]);
    Ok(())
}

#[test]
fn what_cannot_be_allowed_here_is_for_the_computer() -> Result<(), Failure> {
    let mut scene = Scene::new()?;
    let long = format!("echo {}", "a".repeat(3000));
    scene.desk.bridge.set_allow_approvals(false);
    for (command, allowed) in [("cargo test", false), (long.as_str(), true)] {
        scene.desk.bridge.set_allow_approvals(allowed);
        let told = scene.shows(waits(command)?)?;
        assert!(
            matches!(told.last(), Some(ChatEvent::Request(r)) if r.answer == LiveAnswer::Computer),
            "{command}"
        );
    }
    Ok(())
}

#[test]
fn tools_of_every_agent_are_known() {
    for (tool, activity) in [
        ("Read", Activity::Reading),
        ("grep_search", Activity::Reading),
        ("Edit", Activity::Editing),
        ("apply_patch", Activity::Editing),
        ("Bash", Activity::Running),
        ("execute", Activity::Running),
        ("Task", Activity::Other),
    ] {
        assert_eq!(Activity::of(tool), activity, "{tool}");
    }
}
