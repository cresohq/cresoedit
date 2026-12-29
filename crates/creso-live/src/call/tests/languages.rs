use creso_remote::{LiveAnswer, LiveServerMessage};

use super::{Scene, request};
use crate::phrases::Language;
use crate::voice::VoiceEvent;

/// A call in `language` after its greeting, which is returned as well.
fn started(language: Language) -> (Scene, Vec<String>) {
    let mut scene = Scene::speaking(language, Vec::new());
    scene.call.voice(VoiceEvent::Ready, scene.now);
    scene.call.agent_ready(scene.now);
    let greeting = scene.done();
    scene.wait(1);
    (scene, greeting)
}

#[test]
fn only_a_tap_allows_something_where_no_answers_are_known() {
    for (language, yes) in [
        (Language::French, "Oui"),
        (Language::Spanish, "Sí"),
        (Language::Italian, "Sì"),
        (Language::Portuguese, "Sim"),
        (Language::Russian, "Да"),
        (Language::Chinese, "好的"),
        (Language::Japanese, "はい"),
        (Language::Korean, "네"),
    ] {
        for (answer, plan) in [(yes, false), (yes, true), ("Yes", false), ("Okay", false)] {
            let (mut scene, _) = started(language);
            let mut asked = request("r1", true);
            asked.plan = plan;
            scene.call.add_request(asked);
            scene.wait(3);
            let shown = scene.messages.iter().find_map(|message| match message {
                LiveServerMessage::Request(request) => Some(request.answer),
                _ => None,
            });
            assert_eq!(shown, Some(LiveAnswer::Tap), "the card says it, too");
            let tap = language.request(&request("r1", false)).pop();
            let last = scene.done().pop();
            assert_eq!(last, tap.map(|tap| format!("say {tap}")), "{language:?}");
            scene.says(answer);
            assert_eq!(
                scene.done(),
                [String::from("turn 1"), format!("prompt {answer}")],
                "{language:?}"
            );
            scene.call.agent_done(scene.now);
            // Also when the agent has it asked again.
            scene.call.ask_about(request("r1", true));
            scene.wait(3);
            scene.says(answer);
            let done = scene.done();
            assert!(
                !done.iter().any(|step| step.starts_with("answer")),
                "{done:?}"
            );
        }
    }
}

#[test]
fn a_request_for_the_computer_stays_there() {
    let (mut scene, _) = started(Language::French);
    let mut asked = request("r1", true);
    asked.answer = LiveAnswer::Computer;
    scene.call.add_request(asked);
    scene.wait(3);
    assert!(scene.done().concat().contains("que sur l'ordinateur"));
}

#[test]
fn a_call_is_held_in_its_language() {
    let (mut scene, greeting) = started(Language::Chinese);
    assert_eq!(greeting, ["say 你好，我在听。"]);
    scene.says("怎么样了？");
    scene.done();
    scene.wait(4);
    assert_eq!(scene.done(), ["say 请稍等。"]);
    scene.call.agent_text("有两个聊天正在运行。其中");
    assert_eq!(
        scene.done(),
        ["say 有两个聊天正在运行。"],
        "while the agent still writes"
    );
    scene
        .call
        .agent_text("一个在等你。\n```\nx\n```\n详见https://example.com/a。");
    scene.call.agent_done(scene.now);
    assert_eq!(
        scene.done(),
        [
            "say 其中一个在等你。",
            "say 代码内容在文字记录中。",
            "say 详见链接。"
        ]
    );
    scene.says("然后呢？");
    scene.done();
    scene.call.agent_text("好的，我看一下。");
    scene.call.agent_done(scene.now);
    let done = scene.done().concat();
    assert!(
        done.contains("Your turn ended without an answer"),
        "it only wants to look: {done}"
    );
}
