mod languages;
mod understanding;

use std::time::{Duration, Instant};

use creso_remote::{LiveAnswer, LiveLine, LiveRequest, LiveServerMessage, LiveSpeaker, LiveState};

use super::{Action, Call, CallInfo};
use crate::phrases::Language;
use crate::voice::VoiceEvent;

/// A call with a clock, whose voice speaks each sentence for one second.
struct Scene {
    call: Call,
    now: Instant,
    /// Everything but messages and sound, in order.
    done: Vec<String>,
    messages: Vec<LiveServerMessage>,
    /// The request whose question the user heard last.
    heard: Option<String>,
}

impl Scene {
    fn new() -> Self {
        Self::after(Vec::new())
    }

    /// A call that goes on with a saved conversation.
    fn after(earlier: Vec<LiveLine>) -> Self {
        Self::speaking(Language::German, earlier)
    }

    fn speaking(language: Language, earlier: Vec<LiveLine>) -> Self {
        let now = Instant::now();
        let info = CallInfo {
            call_id: String::from("c1"),
            conversation_id: String::from("t1"),
            agent: String::from("Codex"),
            voice: String::from("serena"),
            voices: Vec::new(),
            takes_sound: false,
        };
        let mut scene = Self {
            call: Call::new(info, language, earlier, now),
            now,
            done: Vec::new(),
            messages: Vec::new(),
            heard: None,
        };
        scene.run();
        scene
    }

    /// A call after its greeting.
    fn started() -> Self {
        let mut scene = Self::new();
        scene.call.voice(VoiceEvent::Ready, scene.now);
        scene.call.agent_ready(scene.now);
        scene.wait(1);
        scene.done.clear();
        scene
    }

    /// Does what the call asks for.
    fn run(&mut self) {
        loop {
            let actions = self.call.take_actions();
            if actions.is_empty() {
                return;
            }
            for action in actions {
                match action {
                    Action::Send(message) => {
                        if let LiveServerMessage::Asking { id } = &message {
                            self.heard = Some(id.clone());
                        }
                        self.messages.push(message);
                    }
                    Action::Play { .. } => {}
                    Action::BeginTurn(turn) => self.done.push(format!("turn {turn}")),
                    Action::Say { turn, text, .. } => {
                        self.done.push(format!("say {text}"));
                        let pcm = vec![0; 48_000];
                        self.call.voice(VoiceEvent::Sound { turn, pcm }, self.now);
                        self.call.voice(VoiceEvent::Spoken { turn }, self.now);
                    }
                    Action::Prompt(prompt) => self.done.push(format!("prompt {prompt}")),
                    Action::Cancel => self.done.push(String::from("cancel")),
                    Action::Answer { request, accepted } => {
                        self.done.push(format!("answer {} {accepted}", request.id));
                        self.call.request_answered(accepted);
                    }
                }
            }
        }
    }

    fn wait(&mut self, secs: u64) {
        for _ in 0..secs * 4 {
            self.now += Duration::from_millis(250);
            self.call.tick(self.now);
            self.run();
        }
    }

    fn says(&mut self, text: &str) {
        let answers = self.heard.take();
        self.call.user_said(text, answers.as_deref(), self.now);
        self.run();
    }

    /// Says something without having heard the last question to its end.
    fn says_early(&mut self, text: &str) {
        self.heard = None;
        self.says(text);
    }

    /// IDs of the questions asked since the last time.
    fn asked(&mut self) -> Vec<String> {
        std::mem::take(&mut self.messages)
            .into_iter()
            .filter_map(|message| match message {
                LiveServerMessage::Asking { id } => Some(id),
                _ => None,
            })
            .collect()
    }

    /// What was done since the last time.
    fn done(&mut self) -> Vec<String> {
        self.run();
        std::mem::take(&mut self.done)
    }

    fn state(&self) -> Option<LiveState> {
        self.messages
            .iter()
            .rev()
            .find_map(|message| match message {
                LiveServerMessage::State { state, .. } => Some(*state),
                _ => None,
            })
    }
}

fn request(id: &str, by_voice: bool) -> LiveRequest {
    LiveRequest {
        id: String::from(id),
        workspace_id: String::from("w"),
        chat_id: String::from(id),
        request_id: String::from("7"),
        project: String::from("Shop"),
        chat: String::from("Tests"),
        plan: false,
        command: true,
        title: String::from("Run command"),
        detail: String::from("cargo test"),
        answer: if by_voice {
            LiveAnswer::Voice
        } else {
            LiveAnswer::Tap
        },
        allow_option: None,
        reject_option: None,
    }
}

#[test]
fn a_reply_is_spoken_while_it_is_written() {
    let mut scene = Scene::new();
    assert_eq!(scene.state(), Some(LiveState::Connecting));
    scene.call.agent_ready(scene.now);
    scene.run();
    assert_eq!(scene.state(), Some(LiveState::Connecting));
    scene.call.voice(VoiceEvent::Ready, scene.now);
    assert_eq!(scene.done(), ["say Hallo, ich höre."]);
    assert_eq!(scene.state(), Some(LiveState::Speaking));
    scene.wait(1);
    assert_eq!(scene.state(), Some(LiveState::Listening));

    scene.says("Was ist los?");
    assert_eq!(scene.done(), ["turn 1", "prompt Was ist los?"]);
    assert_eq!(scene.state(), Some(LiveState::Working));
    scene.call.agent_text("Zwei Chats arbeiten. Einer");
    assert_eq!(scene.done(), ["say Zwei Chats arbeiten."]);
    scene.call.agent_text(" wartet.\n```rust\nfn x() {}\n```\n");
    assert_eq!(
        scene.done(),
        ["say Einer wartet.", "say Den Code siehst du im Text."]
    );
    scene.call.agent_done(scene.now);
    scene.run();
    assert_eq!(scene.state(), Some(LiveState::Speaking));
    scene.wait(4);
    assert_eq!(scene.state(), Some(LiveState::Listening));
    let line = scene.messages.iter().rev().find_map(|m| match m {
        LiveServerMessage::Line {
            who: LiveSpeaker::Agent,
            text,
            ..
        } => Some(text.as_str()),
        _ => None,
    });
    assert!(line.is_some_and(|text| text.ends_with("fn x() {}\n```")));
}

#[test]
fn interrupting_stops_the_voice_and_the_agent() {
    let mut scene = Scene::started();
    scene.says("Erzähl mir alles");
    scene.done();
    scene.call.agent_text("Also, es ist so. ");
    scene.call.interrupt(scene.now);
    assert_eq!(scene.done(), ["say Also, es ist so.", "turn 2", "cancel"]);
    // It listens at once, also when the agent takes a while to stop.
    assert_eq!(scene.state(), Some(LiveState::Listening));
    scene.call.agent_text("Zuerst. ");
    // The next prompt waits until the agent has stopped.
    scene.says("Nur die Fehler");
    assert_eq!(scene.done(), ["turn 3"]);
    scene.call.interrupt(scene.now);
    scene.run();
    assert_eq!(scene.state(), Some(LiveState::Listening));
    scene.call.agent_done(scene.now);
    assert_eq!(scene.done(), ["turn 4"]);
    scene.says("Und die Warnungen");
    assert_eq!(
        scene.done(),
        ["turn 5", "prompt Nur die Fehler\n\nUnd die Warnungen"]
    );
}

#[test]
fn an_agent_that_does_not_stop_gets_the_next_prompt_anyway() {
    let mut scene = Scene::started();
    scene.says("Eins");
    scene.says("Zwei");
    assert_eq!(scene.done(), ["turn 1", "prompt Eins", "turn 2", "cancel"]);
    scene.wait(11);
    assert_eq!(
        scene.done().first().map(String::as_str),
        Some("prompt Zwei")
    );
}

#[test]
fn a_slow_agent_does_not_leave_silence() {
    let mut scene = Scene::started();
    scene.says("Was ist los?");
    scene.done();
    scene.wait(2);
    assert_eq!(scene.done(), [""; 0]);
    scene.wait(2);
    assert_eq!(scene.done(), ["say Einen Moment."]);
    scene.wait(45);
    assert_eq!(scene.done(), ["say Ich bin noch dran."; 2]);
}

const NO_ANSWER: &str = "say Darauf habe ich keine Antwort bekommen. Frag mich bitte noch einmal.";

#[test]
fn an_agent_that_only_wants_to_look_is_asked_for_the_answer() {
    let mut scene = Scene::started();
    scene.says("Was ist los?");
    scene.done();
    scene.call.agent_text("Ich schaue mal nach.");
    scene.call.agent_uses_tool();
    scene.wait(9);
    assert_eq!(
        scene.done(),
        ["say Ich schaue mal nach.", "say Ich bin noch dran."]
    );
    scene.call.agent_done(scene.now);
    let done = scene.done();
    assert!(
        done.concat()
            .starts_with("prompt [CresoEdit] Your turn ended")
    );
    // Only once: then the user is told.
    scene.call.agent_text("Moment, ich prüfe das.");
    scene.call.agent_done(scene.now);
    let done = scene.done();
    assert!(
        done.iter().any(|step| NO_ANSWER.starts_with(step)),
        "{done:?}"
    );
    assert!(!done.iter().any(|step| step.starts_with("prompt")));
    scene.says("Was ist los?");
    scene.done();
    scene.call.agent_uses_tool();
    scene.call.agent_text("Es läuft kein Chat.");
    scene.call.agent_done(scene.now);
    assert_eq!(scene.done(), ["say Es läuft kein Chat."]);
}

#[test]
fn messages_without_a_space_between_them_are_kept_apart() {
    let mut scene = Scene::started();
    scene.says("Was ist los?");
    scene.done();
    for delta in [
        "\n\nIch schaue nach.",
        "Ich prüfe z.",
        "B. alle",
        " Projekte.",
    ] {
        scene.call.agent_text(delta);
    }
    scene.call.agent_uses_tool();
    scene.call.agent_text("\n\nAlles ist gut.");
    scene.call.agent_done(scene.now);
    assert_eq!(
        scene.done(),
        [
            "say Ich schaue nach.",
            "say Ich prüfe z.B. alle Projekte.",
            "say Alles ist gut."
        ]
    );
    let shown = scene
        .messages
        .iter()
        .rev()
        .find_map(|message| match message {
            LiveServerMessage::Line { text, .. } => Some(text.as_str()),
            _ => None,
        });
    assert_eq!(
        shown,
        Some("Ich schaue nach.\n\nIch prüfe z.B. alle Projekte.\n\nAlles ist gut.")
    );
}

#[test]
fn an_agent_that_hangs_is_given_up() {
    let mut scene = Scene::started();
    scene.says("Was ist los?");
    scene.wait(100);
    scene.call.agent_uses_tool();
    scene.wait(100);
    assert!(!scene.done().contains(&String::from("cancel")));
    scene.wait(25);
    let done = scene.done();
    assert!(done.contains(&String::from("cancel")), "{done:?}");
    assert!(done.iter().any(|step| NO_ANSWER.starts_with(step)));
    assert_eq!(scene.state(), Some(LiveState::Listening));
}

#[test]
fn a_failed_turn_is_said_and_the_call_goes_on() {
    let mut scene = Scene::started();
    scene.says("Was ist los?");
    scene.done();
    scene.call.agent_failed("quota exceeded", scene.now);
    scene.call.agent_done(scene.now);
    assert_eq!(
        scene.done(),
        ["say Da ist etwas schiefgegangen. Die Meldung steht im Text."]
    );
    scene.says("Nochmal");
    assert_eq!(scene.done(), ["turn 2", "prompt Nochmal"]);
}

#[test]
fn a_request_is_asked_and_answered_by_voice() {
    let mut scene = Scene::started();
    scene.call.add_request(request("r1", true));
    scene.call.add_request(request("r1", true));
    scene.wait(1);
    assert!(scene.done().is_empty(), "not right after the greeting");
    scene.wait(1);
    assert!(scene.done().concat().ends_with("Ist das okay?"));
    scene.says("Was heißt das?");
    assert_eq!(scene.done(), ["turn 1", "say Sag bitte ja oder nein."]);
    scene.says("Ja, bitte");
    assert_eq!(
        scene.done(),
        ["turn 2", "answer r1 true", "say Okay, erlaubt."]
    );
    // From here on it is a conversation again.
    scene.says("Ja");
    assert_eq!(scene.done(), ["turn 3", "prompt Ja"]);
}

#[test]
fn an_answer_that_stays_unclear_goes_to_the_agent() {
    let mut scene = Scene::started();
    scene.call.add_request(request("r1", true));
    scene.wait(3);
    scene.says("Hm");
    scene.done();
    scene.says("Was macht der Chat da?");
    let done = scene.done();
    assert!(
        done.iter()
            .any(|step| step.starts_with("prompt [CresoEdit]") && step.contains("macht der Chat"))
    );
    assert!(!done.iter().any(|step| step.starts_with("answer")));
}

#[test]
fn a_request_that_needs_a_tap_takes_no_spoken_answer() {
    let mut scene = Scene::started();
    scene.call.add_request(request("r1", false));
    scene.wait(3);
    assert!(scene.done().concat().contains("tippen"));
    scene.says("Ja");
    assert_eq!(scene.done(), ["turn 1", "prompt Ja"]);
}

#[test]
fn a_request_answered_elsewhere_is_no_longer_asked() {
    let mut scene = Scene::started();
    scene.call.add_request(request("r1", true));
    scene.wait(3);
    scene.done();
    scene.call.request_gone("r1");
    scene.says("Ja");
    assert_eq!(scene.done(), ["turn 1", "prompt Ja"]);
}

#[test]
fn news_waits_until_nobody_speaks() {
    let mut scene = Scene::started();
    scene.call.hearing(true, scene.now);
    scene.call.add_news(String::from("done"));
    scene.wait(5);
    assert_eq!(scene.done(), [""; 0]);
    scene.call.hearing(false, scene.now);
    scene.wait(1);
    assert_eq!(scene.done(), ["prompt done"]);
}

#[test]
fn a_sentence_waits_while_the_user_speaks() {
    let mut scene = Scene::started();
    scene.says("Los");
    scene.done();
    scene.call.hearing(true, scene.now);
    scene.call.agent_text("Alles ist fertig. ");
    assert_eq!(scene.done(), [""; 0]);
    scene.call.hearing(false, scene.now);
    assert_eq!(scene.done(), ["say Alles ist fertig."]);
}

#[test]
fn a_phone_that_returns_sees_the_whole_call() {
    let mut scene = Scene::started();
    scene.says("Los");
    scene.call.add_request(request("r1", true));
    scene.run();
    scene.call.disconnected();
    scene.call.agent_text("Fertig. ");
    scene.call.agent_done(scene.now);
    scene.wait(10);
    assert!(
        !scene.done().concat().contains("Tests"),
        "nobody would hear the question"
    );
    scene.messages.clear();
    scene.call.reconnected();
    scene.run();
    let kinds: Vec<&str> = scene
        .messages
        .iter()
        .map(|message| match message {
            LiveServerMessage::Started { .. } => "started",
            LiveServerMessage::Line { .. } => "line",
            LiveServerMessage::Request(_) => "request",
            LiveServerMessage::State { .. } => "state",
            _ => "other",
        })
        .collect();
    assert_eq!(
        kinds,
        ["started", "line", "line", "line", "request", "state"]
    );
}

#[test]
fn a_question_that_was_not_heard_takes_no_answer() {
    let mut scene = Scene::started();
    scene.call.add_request(request("r1", true));
    scene.wait(3);
    assert_eq!(scene.asked(), ["r1"]);
    scene.done();
    scene.says_early("Ja");
    let done = scene.done();
    assert!(!done.iter().any(|step| step.starts_with("answer")));
    assert!(done.concat().contains("has not heard the whole question"));
    scene.call.agent_text("Hör erst die Frage zu Ende.");
    scene.call.agent_done(scene.now);
    scene.wait(3);
    assert_eq!(scene.asked(), ["r1"], "it is asked again");
    scene.done();
    scene.says("Ja");
    assert!(scene.done().contains(&String::from("answer r1 true")));
}

#[test]
fn an_answer_belongs_to_the_question_the_user_heard() {
    let mut scene = Scene::started();
    scene.call.add_request(request("r1", true));
    scene.wait(3);
    // The phone was away: it heard the question about r1, but its answer comes late.
    scene.call.disconnected();
    scene.call.reconnected();
    scene.call.add_request(request("r2", true));
    scene.wait(6);
    assert_eq!(scene.asked(), ["r1", "r1"], "the first one is asked again");
    scene.done();
    scene.heard = Some(String::from("r2"));
    scene.says("Ja");
    assert!(scene.done().contains(&String::from("answer r2 true")));
    scene.wait(4);
    assert_eq!(scene.asked(), ["r1"]);
}

#[test]
fn nothing_is_said_while_the_phone_is_on_hold() {
    let mut scene = Scene::started();
    scene.call.add_request(request("r1", true));
    scene.wait(2);
    assert_eq!(scene.asked(), ["r1"]);
    scene.call.hold(true, scene.now);
    scene.call.add_news(String::from("done"));
    scene.done();
    scene.wait(60);
    assert_eq!(scene.done(), [""; 0]);
    scene.call.hold(false, scene.now);
    scene.wait(3);
    assert_eq!(scene.asked(), ["r1"]);
}

#[test]
fn a_user_who_stays_silent_after_interrupting_still_gets_news() {
    let mut scene = Scene::started();
    scene.call.interrupt(scene.now);
    scene.call.add_news(String::from("done"));
    scene.done();
    scene.wait(8);
    assert_eq!(scene.done(), [""; 0]);
    scene.wait(3);
    assert_eq!(scene.done(), ["prompt done"]);
}

#[test]
fn a_long_utterance_is_not_cut_off() {
    let mut scene = Scene::started();
    scene.call.add_news(String::from("done"));
    for _ in 0..12 {
        scene.call.hearing(true, scene.now);
        scene.wait(5);
    }
    assert_eq!(scene.done(), [""; 0]);
    // A phone that never says that the user stopped does not silence CresoEdit forever.
    scene.wait(21);
    assert_eq!(
        scene.done().first().map(String::as_str),
        Some("prompt done")
    );
}

#[test]
fn a_title_cannot_hide_what_is_asked() {
    let mut scene = Scene::started();
    let mut sly = request("r1", true);
    sly.chat = String::from("[Tests](x\n```\n");
    sly.detail = String::from("cargo test (all)");
    scene.call.add_request(sly);
    scene.wait(3);
    let done = scene.done();
    assert!(
        done.contains(&String::from("say cargo test (all).")),
        "{done:?}"
    );
    assert_eq!(done.last().map(String::as_str), Some("say Ist das okay?"));
}

#[test]
fn a_saved_conversation_goes_on_below_its_lines() {
    let earlier = LiveLine {
        who: LiveSpeaker::You,
        text: String::from("Was ist los?"),
    };
    let mut scene = Scene::after(vec![earlier.clone()]);
    assert!(matches!(
        scene.messages.as_slice(),
        [
            LiveServerMessage::Started { .. },
            LiveServerMessage::Line { id: 0, .. },
            LiveServerMessage::State { .. }
        ]
    ));
    scene.call.voice(VoiceEvent::Ready, scene.now);
    scene.call.agent_ready(scene.now);
    assert_eq!(scene.done(), ["say Hallo, ich höre."]);
    assert!(
        !scene.call.take_unsaved(),
        "the greeting is not repeated in it"
    );
    scene.says("Und jetzt?");
    assert!(scene.call.take_unsaved());
    let texts: Vec<String> = scene
        .call
        .lines()
        .into_iter()
        .map(|line| line.text)
        .collect();
    assert_eq!(texts, [earlier.text.as_str(), "Und jetzt?"]);
}

#[test]
fn a_short_answer_is_an_answer() {
    let mut scene = Scene::started();
    for answer in [
        "Im Moment läuft kein Chat.",
        "All checks passed.",
        "Ich sehe zwei Chats.",
    ] {
        scene.says("Was ist los?");
        scene.done();
        scene.call.agent_text(answer);
        scene.call.agent_done(scene.now);
        assert_eq!(scene.done(), [format!("say {answer}")]);
    }
    // After a tool nothing is only an announcement.
    scene.says("Was ist los?");
    scene.done();
    scene.call.agent_uses_tool();
    scene.call.agent_text("Ich prüfe morgen weiter.");
    scene.call.agent_done(scene.now);
    assert_eq!(scene.done(), ["say Ich prüfe morgen weiter."]);
}

#[test]
fn an_agent_that_has_a_question_asked_needs_no_answer() {
    let mut scene = Scene::started();
    scene.says("Frag mich nach der Freigabe");
    scene.done();
    scene.call.agent_uses_tool();
    scene.call.ask_about(request("r1", true));
    scene.call.agent_done(scene.now);
    assert_eq!(scene.done(), [""; 0]);
    scene.wait(3);
    assert_eq!(scene.asked(), ["r1"]);
}

#[test]
fn code_stays_unspoken_when_it_looks_like_a_new_message() {
    let mut scene = Scene::started();
    scene.says("Zeig es mir");
    scene.done();
    for delta in [
        "So geht es:\n```java\nimport java.util.",
        "List;\n```\n",
        "Das war es schon.",
    ] {
        scene.call.agent_text(delta);
    }
    scene.call.agent_done(scene.now);
    assert_eq!(
        scene.done(),
        [
            "say So geht es:",
            "say Den Code siehst du im Text.",
            "say Das war es schon."
        ]
    );
}

#[test]
fn news_counts_as_told_only_when_the_agent_talked_about_it() {
    let mut scene = Scene::started();
    scene.call.add_news(String::from("done"));
    scene.wait(2);
    assert_eq!(scene.done(), ["prompt done"]);
    assert_eq!(
        scene.call.untold_news(),
        ["done"],
        "the user may hang up now"
    );
    // The user is faster than the agent.
    scene.says("Warte");
    scene.call.agent_done(scene.now);
    scene.call.agent_text("Okay, ich warte so lange.");
    scene.call.agent_done(scene.now);
    scene.done();
    scene.wait(4);
    assert_eq!(scene.done(), ["prompt done"]);
    scene.call.agent_failed("quota exceeded", scene.now);
    scene.wait(5);
    assert_eq!(
        scene.call.untold_news(),
        ["done"],
        "a later call tries again"
    );
    assert!(!scene.done().contains(&String::from("prompt done")));

    scene.call.add_news(String::from("more"));
    scene.wait(2);
    scene.call.agent_text("Der Chat ist fertig.");
    assert_eq!(scene.call.untold_news(), ["done"]);
}

#[test]
fn an_agent_that_thinks_for_long_is_not_given_up() {
    let mut scene = Scene::started();
    scene.says("Was ist los?");
    for _ in 0..4 {
        scene.wait(60);
        scene.call.agent_is_alive();
    }
    assert!(!scene.done().contains(&String::from("cancel")));
}
