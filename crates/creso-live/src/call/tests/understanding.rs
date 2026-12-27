use std::time::Duration;

use creso_remote::{LiveServerMessage, LiveSpeaker, LiveState};

use super::{Scene, request};

const LIMIT: Duration = Duration::from_secs(5);

impl Scene {
    /// Says something the computer writes down itself. Returns the line.
    fn speaks(&mut self, draft: &str) -> u32 {
        let line = self
            .call
            .user_spoke(draft, self.heard.take(), LIMIT, self.now);
        self.run();
        line
    }

    fn understands(&mut self, line: u32, text: Option<&str>) {
        self.call.understood(line, text, self.now);
        self.run();
    }

    /// What the phone showed for the user, in order.
    fn shown(&self) -> Vec<String> {
        let lines = self.messages.iter().filter_map(|message| match message {
            LiveServerMessage::Line { id, who, text } if *who == LiveSpeaker::You => {
                Some(format!("{id} {text}"))
            }
            _ => None,
        });
        lines.collect()
    }
}

#[test]
fn the_better_text_replaces_the_one_of_the_phone() {
    let mut scene = Scene::started();
    let line = scene.speaks("starte cargo klippe");
    assert_eq!(scene.done(), ["turn 1"], "the agent waits");
    assert_eq!(scene.state(), Some(LiveState::Working));
    scene.understands(line, Some(" Starte cargo clippy. "));
    assert_eq!(scene.done(), ["prompt Starte cargo clippy."]);
    let shown = [
        format!("{line} starte cargo klippe"),
        format!("{line} Starte cargo clippy."),
    ];
    assert_eq!(scene.shown(), shown);
    assert!(
        scene
            .call
            .lines()
            .iter()
            .all(|line| !line.text.contains("klippe"))
    );
    scene.understands(line, Some("again"));
    assert_eq!(scene.done(), [""; 0], "it was answered already");
}

#[test]
fn the_text_of_the_phone_is_used_when_there_is_no_better_one() {
    let mut scene = Scene::started();
    for (draft, text) in [("eins", None), ("zwei", Some("  "))] {
        let line = scene.speaks(draft);
        scene.done();
        scene.understands(line, text);
        assert_eq!(scene.done(), [format!("prompt {draft}")]);
        scene.call.agent_text("Gut.");
        scene.call.agent_done(scene.now);
        scene.wait(2);
        scene.done();
    }
    let line = scene.speaks("drei");
    scene.done();
    scene.wait(4);
    assert_eq!(scene.done(), [""; 0]);
    scene.wait(1);
    assert_eq!(scene.done(), ["prompt drei"], "it took too long");
    scene.understands(line, Some("late"));
    assert_eq!(scene.done(), [""; 0]);
}

#[test]
fn nothing_new_is_said_while_a_sentence_is_written_down() {
    let mut scene = Scene::started();
    scene.wait(2);
    let line = scene.speaks("hallo");
    scene.call.add_news(String::from("done"));
    scene.call.add_request(request("r1", true));
    scene.done();
    scene.wait(4);
    assert_eq!(scene.done(), [""; 0]);
    scene.understands(line, None);
    assert_eq!(scene.done(), ["prompt hallo"]);
}

#[test]
fn the_next_sentence_does_not_lose_the_one_before() {
    let mut scene = Scene::started();
    let first = scene.speaks("erst das");
    let second = scene.speaks("dann das");
    scene.understands(first, Some("too late"));
    scene.understands(second, Some("Dann das."));
    scene.wait(11);
    let done = scene.done().join("|");
    assert!(
        done.contains("prompt erst das") && done.contains("prompt Dann das."),
        "{done}"
    );
}

#[test]
fn an_interruption_keeps_what_was_said_before() {
    let mut scene = Scene::started();
    let line = scene.speaks("starte die tests");
    scene.call.interrupt(scene.now);
    scene.understands(line, Some("Starte die Tests."));
    assert_eq!(scene.done(), ["turn 1", "turn 2"]);
    scene.says("und zwar alle");
    assert_eq!(
        scene.done(),
        ["turn 3", "prompt Starte die Tests.\n\nund zwar alle"]
    );
}

#[test]
fn a_permission_needs_both_texts_not_to_contradict_each_other() {
    for (draft, text, expected) in [
        ("jahr", "Ja.", "answer r1 true"),
        ("nein", "Nein.", "answer r1 false"),
        ("nein", "Ja.", "say Sag bitte ja oder nein."),
        ("ja", "Nein.", "say Sag bitte ja oder nein."),
    ] {
        let mut scene = Scene::started();
        scene.call.add_request(request("r1", true));
        scene.wait(3);
        let line = scene.speaks(draft);
        scene.done();
        scene.understands(line, Some(text));
        assert_eq!(scene.done().first().map(String::as_str), Some(expected));
    }
}
