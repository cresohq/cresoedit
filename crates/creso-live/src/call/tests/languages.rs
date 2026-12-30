use creso_remote::{LiveAnswer, LiveServerMessage};

use super::{Scene, request};
use crate::phrases::Language;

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
            let (mut scene, _) = Scene::joined(language, false);
            let mut asked = request("r1", true);
            asked.plan = plan;
            scene.requests(asked);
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
            let done = scene.done();
            assert_eq!(
                done,
                [
                    String::from("turn 1"),
                    format!("say {}", language.phrases().needs_tap)
                ],
                "{language:?}"
            );
        }
    }
}

#[test]
fn a_request_for_the_computer_stays_there() {
    let (mut scene, _) = Scene::joined(Language::French, false);
    let mut asked = request("r1", true);
    asked.answer = LiveAnswer::Computer;
    scene.requests(asked);
    scene.wait(3);
    assert!(scene.done().concat().contains("que sur l'ordinateur"));
}

#[test]
fn a_call_is_held_in_its_language() {
    let (mut scene, greeting) = Scene::joined(Language::Chinese, false);
    assert_eq!(greeting, ["say 你好，我在听。"]);
    scene.says("怎么样了？");
    scene.done();
    scene.wait(4);
    scene.begins("怎么样了？");
    assert_eq!(scene.done(), ["say 请稍等。"]);
    scene.writes("有两个聊天正在运行。其中");
    assert_eq!(
        scene.done(),
        ["say 有两个聊天正在运行。"],
        "while the agent still writes"
    );
    scene.writes("一个在等你。\n```\nx\n```\n详见https://example.com/a。");
    scene.ends();
    assert_eq!(
        scene.done(),
        [
            "say 其中一个在等你。",
            "say 代码内容在文字记录中。",
            "say 详见链接。"
        ]
    );
}
