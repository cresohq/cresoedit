use creso_remote::LiveAnswer;

use super::{Notice, Watch, answer};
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
    desk.set_chats(vec![chat("a", "idle", &before)?])?;
    watch.expect(PROJECT, "a", Some(2));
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
