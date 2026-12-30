use creso_remote::{LiveAnswer, LiveState};

use super::{Scene, request};
use crate::chat::ChatEvent;
use crate::phrases::Language;
use crate::voice::VoiceEvent;

#[test]
fn a_request_is_asked_and_answered_by_voice() {
    let mut scene = Scene::started();
    scene.asks("Lauf die Tests");
    scene.requests(request("r1", true));
    scene.wait(1);
    assert!(scene.done().concat().ends_with("Ist das okay?"));
    assert_eq!(scene.state(), Some(LiveState::Speaking));
    scene.wait(4);
    assert_eq!(scene.state(), Some(LiveState::Listening));
    scene.says("Was heißt das?");
    assert_eq!(scene.done(), ["turn 2", "say Sag bitte ja oder nein."]);
    scene.says("Ja, bitte");
    assert_eq!(
        scene.done(),
        ["turn 3", "answer r1 true", "say Okay, erlaubt."]
    );
    scene.happens(ChatEvent::RequestGone(String::from("r1")));
    scene.ends();
    scene.done();
    // From here on it is a conversation again.
    scene.says("Ja");
    assert_eq!(scene.done(), ["turn 4", "prompt Ja"]);
}

#[test]
fn a_request_that_waited_before_the_call_is_asked_at_once() {
    let mut scene = Scene::new(Language::German);
    scene.happens(ChatEvent::Joined { working: true });
    scene.requests(request("r1", true));
    scene.call.voice(VoiceEvent::Ready, scene.now);
    assert_eq!(scene.done(), ["say Hallo, ich höre."]);
    scene.wait(3);
    assert_eq!(scene.asked(), ["r1"]);
}

#[test]
fn an_answer_that_stays_unclear_goes_to_the_agent() {
    let mut scene = Scene::started();
    scene.asks("Lauf die Tests");
    scene.requests(request("r1", true));
    scene.wait(3);
    scene.says("Hm");
    scene.done();
    scene.says("Nimm lieber die schnellen Tests");
    let done = scene.done();
    let message = String::from("prompt Nimm lieber die schnellen Tests");
    assert!(done.contains(&message), "{done:?}");
    assert!(!done.iter().any(|step| step.starts_with("answer")));
}

#[test]
fn a_request_that_needs_a_tap_takes_no_spoken_answer() {
    let mut scene = Scene::started();
    scene.asks("Lösch das");
    let mut plan = request("r1", false);
    plan.plan = true;
    scene.requests(plan);
    scene.wait(3);
    assert!(scene.done().concat().contains("tippen"));
    // As a message it would reject the plan.
    scene.says("Ja");
    assert_eq!(
        scene.done(),
        ["turn 2", "say Dafür musst du auf dem Handy tippen."]
    );
    scene.says("Lass die Datenbank bitte so, wie sie ist");
    assert_eq!(
        scene.done(),
        ["turn 3", "prompt Lass die Datenbank bitte so, wie sie ist"]
    );
}

#[test]
fn a_remark_cannot_reject_a_plan_reserved_for_the_computer() {
    let mut scene = Scene::started();
    let mut plan = request("r1", false);
    plan.plan = true;
    plan.answer = LiveAnswer::Computer;
    scene.requests(plan);
    scene.says("Was ist der nächste Schritt?");
    let hint = Language::German.phrases().needs_computer;
    assert_eq!(scene.done(), ["turn 1", &format!("say {hint}")]);
}

#[test]
fn a_request_answered_elsewhere_is_no_longer_asked() {
    let mut scene = Scene::started();
    scene.requests(request("r1", true));
    scene.wait(3);
    scene.done();
    scene.happens(ChatEvent::RequestGone(String::from("r1")));
    scene.says("Ja");
    assert_eq!(
        scene.done(),
        [
            "turn 1",
            "say Das ging nicht mehr.",
            "say Schau bitte auf dein Handy."
        ]
    );
}
