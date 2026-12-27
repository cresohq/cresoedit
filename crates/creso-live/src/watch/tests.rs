use creso_remote::LiveAnswer;

use super::{Notice, START_LIMIT, Watch, answer};
use crate::test_desk::{Desk, Failure, PROJECT, asks, chat};

#[test]
fn new_requests_are_told_and_old_ones_only_on_demand() -> Result<(), Failure> {
    let desk = Desk::new()?;
    let mut watch = Watch::default();
    let old = asks(chat("old", "waiting_for_approval", &[])?, "cargo test")?;
    let new = asks(chat("new", "waiting_for_approval", &[])?, "cargo test")?;
    desk.set_chats(vec![old.clone()])?;
    assert_eq!(watch.poll(&desk.bridge), []);
    desk.set_chats(vec![old, new.clone()])?;
    let told = watch.poll(&desk.bridge);
    // Both requests have the same ID in their chats.
    assert!(
        matches!(told.as_slice(), [Notice::Request(r)] if r.chat_id == "new" && r.answer == LiveAnswer::Voice)
    );
    assert_eq!(watch.poll(&desk.bridge), []);

    let asked = watch.request(&desk.bridge, PROJECT, "old");
    assert!(asked.is_some_and(|request| request.chat_id == "old"));
    desk.set_chats(vec![new])?;
    let gone = watch.poll(&desk.bridge);
    assert!(matches!(gone.as_slice(), [Notice::Gone(id)] if id.contains("/old/")));
    Ok(())
}

#[test]
fn the_end_of_a_turn_is_told_once_with_its_result() -> Result<(), Failure> {
    let desk = Desk::new()?;
    let mut watch = Watch::default();
    let before = [("User", "Hi"), ("Assistant", "Old answer")];
    let idle = chat("a", "idle", &before)?;
    desk.set_chats(vec![idle.clone()])?;
    watch.expect(PROJECT, "a", Some(&idle));
    assert_eq!(watch.poll(&desk.bridge), [], "it has not started yet");
    desk.set_chats(vec![chat("a", "working", &before)?])?;
    assert_eq!(watch.poll(&desk.bridge), []);
    let after = [
        before.as_slice(),
        &[("User", "Fix"), ("Assistant", "Fixed")],
    ]
    .concat();
    desk.set_chats(vec![chat("a", "idle", &after)?])?;
    let ended = Notice::Ended {
        project: String::from("Shop"),
        chat: String::from("Chat a"),
        error: None,
        last: String::from("Fixed"),
    };
    assert_eq!(watch.poll(&desk.bridge), [ended]);
    assert_eq!(watch.poll(&desk.bridge), []);
    Ok(())
}

#[test]
fn an_answer_reaches_only_the_request_the_user_heard() -> Result<(), Failure> {
    let desk = Desk::new()?;
    let mut watch = Watch::default();
    let waiting = |command| asks(chat("a", "waiting_for_approval", &[])?, command);
    desk.set_chats(vec![waiting("cargo test")?])?;
    let asked = watch
        .request(&desk.bridge, PROJECT, "a")
        .ok_or("no request")?;

    // Another command with the same ID in the meantime.
    desk.set_chats(vec![waiting("cargo build")?])?;
    assert!(!answer(&desk.bridge, &asked, true));
    desk.set_chats(vec![waiting("cargo test")?])?;
    desk.bridge.set_allow_approvals(false);
    assert!(!answer(&desk.bridge, &asked, true));
    let shown = watch.request(&desk.bridge, PROJECT, "a").ok_or("none")?;
    assert_eq!(shown.answer, LiveAnswer::Computer);
    desk.bridge.set_allow_approvals(true);
    assert!(answer(&desk.bridge, &asked, false));

    desk.set_chats(vec![waiting("git push")?])?;
    let risky = watch.request(&desk.bridge, PROJECT, "a").ok_or("none")?;
    assert_eq!(risky.answer, LiveAnswer::Tap);
    assert!(!answer(&desk.bridge, &risky, true));
    Ok(())
}

#[test]
fn an_old_error_is_not_the_result_of_a_new_message() -> Result<(), Failure> {
    let desk = Desk::new()?;
    let mut watch = Watch::default();
    let failed = |messages: &[(&str, &str)]| -> Result<_, Failure> {
        let mut chat = chat("a", "error", messages)?;
        chat.summary.last_error = Some(String::from("quota exceeded"));
        Ok(chat)
    };
    let before = [("User", "Hi")];
    let old = failed(&before)?;
    desk.set_chats(vec![old.clone()])?;
    watch.expect(PROJECT, "a", Some(&old));
    assert_eq!(watch.poll(&desk.bridge), [], "that was the turn before");
    desk.set_chats(vec![chat("a", "working", &before)?])?;
    assert_eq!(watch.poll(&desk.bridge), []);
    desk.set_chats(vec![failed(&before)?])?;
    let told = watch.poll(&desk.bridge);
    assert!(
        matches!(told.as_slice(), [Notice::Ended { error: Some(error), .. }] if error == "quota exceeded")
    );
    Ok(())
}

#[test]
fn a_message_that_was_not_sent_leaves_the_turn_before() -> Result<(), Failure> {
    let desk = Desk::new()?;
    let mut watch = Watch::default();
    watch.expect(PROJECT, "a", None);
    let working = chat("a", "working", &[("User", "Fix")])?;
    desk.set_chats(vec![working.clone()])?;
    assert_eq!(watch.poll(&desk.bridge), []);
    let earlier = watch.expect(PROJECT, "a", Some(&working));
    watch.take_back(PROJECT, "a", earlier);
    let done = [("User", "Fix"), ("Assistant", "Fixed")];
    desk.set_chats(vec![chat("a", "idle", &done)?])?;
    let told = watch.poll(&desk.bridge);
    assert!(matches!(told.as_slice(), [Notice::Ended { last, .. }] if last == "Fixed"));

    let nothing = watch.expect(PROJECT, "a", None);
    watch.take_back(PROJECT, "a", nothing);
    assert_eq!(watch.poll(&desk.bridge), []);
    Ok(())
}

#[test]
fn a_command_that_is_not_shown_in_full_cannot_be_allowed() -> Result<(), Failure> {
    let desk = Desk::new()?;
    let long = format!("echo {}", "a".repeat(3000));
    desk.set_chats(vec![asks(chat("a", "waiting_for_approval", &[])?, &long)?])?;
    let request = Watch::default().request(&desk.bridge, PROJECT, "a");
    assert!(request.is_some_and(|request| request.answer == LiveAnswer::Computer));
    Ok(())
}

#[test]
fn a_later_call_hears_what_ended_meanwhile() -> Result<(), Failure> {
    let desk = Desk::new()?;
    let mut watch = Watch::default();
    let before = chat("a", "idle", &[("User", "Hi"), ("Assistant", "Old answer")])?;
    desk.set_chats(vec![before.clone()])?;
    watch.expect(PROJECT, "a", Some(&before));
    let followed = watch.followed();
    assert_eq!(followed.len(), 1);

    let messages = [
        ("User", "Hi"),
        ("Assistant", "Old answer"),
        ("User", "Fix"),
        ("Assistant", "Fixed"),
    ];
    desk.set_chats(vec![chat("a", "idle", &messages)?])?;
    let mut later = Watch::default();
    later.follow(followed);
    assert!(
        matches!(later.poll(&desk.bridge).as_slice(), [Notice::Ended { last, .. }] if last == "Fixed")
    );
    assert!(later.followed().is_empty());
    Ok(())
}

#[test]
fn work_of_an_earlier_call_waits_for_its_project() -> Result<(), Failure> {
    let desk = Desk::new()?;
    let mut watch = Watch::default();
    let failed = |messages: &[(&str, &str)]| -> Result<_, Failure> {
        let mut chat = chat("a", "error", messages)?;
        chat.summary.last_error = Some(String::from("quota"));
        Ok(chat)
    };
    let before = failed(&[("User", "Hi")])?;
    watch.expect(PROJECT, "a", Some(&before));
    watch.expect("closed", "b", None);
    let mut later = Watch::default();
    later.follow(watch.followed());
    for turn in later.turns.values_mut() {
        turn.since -= START_LIMIT * 2;
    }
    desk.set_chats(vec![before])?;
    // The error is the one from before, and the other project is not open.
    assert_eq!(later.poll(&desk.bridge).len(), 1, "the retry never started");
    assert_eq!(later.followed().len(), 1);

    let mut soon = Watch::default();
    soon.follow(watch.followed());
    assert_eq!(soon.poll(&desk.bridge), []);
    assert_eq!(soon.followed().len(), 2);
    Ok(())
}
