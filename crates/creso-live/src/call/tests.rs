mod languages;
mod requests;
mod understanding;

use std::time::{Duration, Instant};

use creso_remote::{LiveAnswer, LiveRequest, LiveServerMessage, LiveSpeaker, LiveState};

use super::{Action, Call, CallInfo};
use crate::chat::{Activity, ChatEvent};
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
    /// A call with a chat that has not been found yet.
    fn new(language: Language) -> Self {
        let now = Instant::now();
        let info = CallInfo {
            call_id: String::from("c1"),
            agent: String::from("Codex"),
            voice: String::from("serena"),
            voices: Vec::new(),
            takes_sound: false,
        };
        let mut scene = Self {
            call: Call::new(info, language, now),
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
        Self::joined(Language::German, false).0
    }

    /// A call after its greeting, which is returned as well. The chat may already work.
    fn joined(language: Language, working: bool) -> (Self, Vec<String>) {
        let mut scene = Self::new(language);
        scene.call.voice(VoiceEvent::Ready, scene.now);
        scene.happens(ChatEvent::Joined { working });
        let greeting = scene.done();
        scene.wait(1);
        (scene, greeting)
    }

    fn happens(&mut self, event: ChatEvent) {
        self.call.chat(event, self.now);
        self.run();
    }

    /// The chat takes `text` as a message and begins to work.
    fn begins(&mut self, text: &str) {
        self.happens(ChatEvent::Message(text.to_owned()));
        self.happens(ChatEvent::Working);
    }

    /// The user says `text`, and the chat begins to work on it. Forgets what was done.
    fn asks(&mut self, text: &str) {
        self.says(text);
        self.begins(text);
        self.done.clear();
    }

    fn writes(&mut self, text: &str) {
        self.happens(ChatEvent::Text(text.to_owned()));
    }

    fn uses(&mut self, activity: Activity) {
        self.happens(ChatEvent::Tool(activity));
    }

    fn ends(&mut self) {
        self.happens(ChatEvent::Ended { error: None });
    }

    fn requests(&mut self, request: LiveRequest) {
        self.happens(ChatEvent::Request(Box::new(request)));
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

    /// Whether the phone offers to stop the work.
    fn shows_working(&self) -> Option<bool> {
        let mut messages = self.messages.iter().rev();
        messages.find_map(|message| match message {
            LiveServerMessage::State { working, .. } => Some(*working),
            _ => None,
        })
    }

    /// The lines on the phone from `from`, each with its last text.
    fn lines(&self, from: LiveSpeaker) -> Vec<&str> {
        let mut lines = std::collections::BTreeMap::new();
        for message in &self.messages {
            if let LiveServerMessage::Line { id, who, text } = message
                && *who == from
            {
                lines.insert(id, text.as_str());
            }
        }
        lines.into_values().collect()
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

const NOTHING: [&str; 0] = [];

#[test]
fn a_reply_is_spoken_while_it_is_written() {
    let mut scene = Scene::new(Language::German);
    scene.happens(ChatEvent::Joined { working: false });
    assert_eq!(scene.state(), Some(LiveState::Connecting));
    scene.call.voice(VoiceEvent::Ready, scene.now);
    assert_eq!(scene.done(), ["say Hallo, ich höre."]);
    assert_eq!(scene.state(), Some(LiveState::Speaking));
    scene.wait(1);
    assert_eq!(scene.state(), Some(LiveState::Listening));

    scene.says("Was ist los?");
    assert_eq!(scene.done(), ["turn 1", "prompt Was ist los?"]);
    assert_eq!(scene.state(), Some(LiveState::Working));
    scene.begins("Was ist los?");
    scene.writes("Zwei Tests schlagen fehl. Einer");
    assert_eq!(scene.done(), ["say Zwei Tests schlagen fehl."]);
    scene.writes(" ist neu dabei.\n```rust\nfn x() {}\n```\n");
    assert_eq!(
        scene.done(),
        [
            "say Einer ist neu dabei.",
            "say Den Code siehst du im Text."
        ]
    );
    scene.ends();
    assert_eq!(scene.done(), NOTHING);
    scene.wait(4);
    assert_eq!(scene.state(), Some(LiveState::Listening));
    let shown = scene.lines(LiveSpeaker::Agent);
    assert!(shown.concat().ends_with("fn x() {}\n```"), "{shown:?}");
    assert_eq!(scene.lines(LiveSpeaker::You), ["Was ist los?"]);
}

#[test]
fn speaking_and_typing_take_turns_in_one_chat() {
    let mut scene = Scene::started();
    for (text, spoken) in [("eins", true), ("zwei", false), ("drei", true)] {
        if spoken {
            scene.says(text);
        }
        scene.begins(text);
        scene.done();
        scene.writes("Das habe ich verstanden.");
        scene.ends();
        assert_eq!(scene.done(), ["say Das habe ich verstanden."], "{text}");
        scene.wait(2);
    }
    assert_eq!(scene.lines(LiveSpeaker::You), ["eins", "zwei", "drei"]);
}

#[test]
fn interrupting_silences_the_voice_and_the_chat_works_on() {
    let mut scene = Scene::started();
    scene.asks("Erzähl mir alles");
    scene.writes("Also, die Sache ist so. ");
    scene.call.interrupt(scene.now);
    assert_eq!(
        scene.done(),
        ["say Also, die Sache ist so.", "turn 2"],
        "nothing is canceled"
    );
    assert_eq!(scene.state(), Some(LiveState::Listening));
    assert_eq!(scene.shows_working(), Some(true));
    scene.writes("Das wollte niemand mehr hören. ");
    scene.uses(Activity::Editing);
    scene.wait(11);
    scene.done();
    scene.writes("Der Fehler ist behoben.");
    scene.ends();
    assert_eq!(scene.done(), ["say Der Fehler ist behoben."]);
}

#[test]
fn a_result_that_comes_while_the_user_wants_quiet_is_told_later() {
    let mut scene = Scene::started();
    scene.asks("Behebe den Fehler");
    scene.uses(Activity::Editing);
    scene.call.interrupt(scene.now);
    scene.writes("Der Fehler ist behoben.");
    scene.ends();
    assert_eq!(scene.done(), ["turn 2"]);
    scene.says("Und die Warnungen?");
    assert_eq!(
        scene.done(),
        [
            "turn 3",
            "prompt Und die Warnungen?",
            "say Der Fehler ist behoben."
        ]
    );
}

#[test]
fn stopping_the_work_is_something_else_than_silence() {
    let mut scene = Scene::started();
    scene.call.stop_work(scene.now);
    assert_eq!(
        scene.done(),
        ["turn 1"],
        "late tap still advances the phone's turn"
    );
    assert!(matches!(
        scene.messages.last(),
        Some(LiveServerMessage::State { turn: 1, .. })
    ));
    assert_eq!(scene.shows_working(), Some(false));
    scene.asks("Räum alles auf");
    scene.uses(Activity::Editing);
    scene.call.stop_work(scene.now);
    assert_eq!(scene.done(), ["turn 3", "cancel"]);
    scene.writes("Ich habe erst");
    scene.ends();
    assert_eq!(scene.done(), ["say Okay, ich habe die Arbeit gestoppt."]);
    assert_eq!(scene.shows_working(), Some(false));
}

#[test]
fn a_call_can_start_while_the_chat_works() {
    let (mut scene, greeting) = Scene::joined(Language::German, true);
    assert_eq!(
        greeting,
        [
            "say Hallo, ich arbeite gerade noch.",
            "say Ich sage Bescheid, wenn ich fertig bin."
        ]
    );
    assert_eq!(scene.shows_working(), Some(true));
    scene.writes("Zuerst die Tests.");
    scene.uses(Activity::Running);
    scene.writes("Alle Tests sind grün.");
    assert_eq!(scene.done(), NOTHING);
    scene.ends();
    assert_eq!(scene.done(), ["say Alle Tests sind grün."]);
}

#[test]
fn what_is_said_during_the_work_waits_like_a_typed_message() {
    let mut scene = Scene::started();
    scene.asks("Behebe den Fehler");
    scene.uses(Activity::Editing);
    scene.says("Und lauf danach die Tests");
    assert_eq!(
        scene.done(),
        [
            "turn 2",
            "say Verstanden, das kommt als Nächstes dran.",
            "prompt Und lauf danach die Tests"
        ]
    );
    scene.writes("Der Fehler ist behoben.");
    // The next turn follows without a break.
    scene.happens(ChatEvent::Message(String::from(
        "Und lauf danach die Tests",
    )));
    assert_eq!(scene.done(), ["say Der Fehler ist behoben."]);
    scene.writes("Die Tests laufen jetzt. ");
    assert_eq!(scene.done(), ["say Die Tests laufen jetzt."]);
    assert_eq!(scene.lines(LiveSpeaker::You).len(), 2, "each only once");
}

#[test]
fn long_work_is_not_silent() {
    let mut scene = Scene::started();
    scene.says("Bau alles um");
    scene.done();
    scene.wait(2);
    assert_eq!(scene.done(), NOTHING);
    scene.wait(2);
    assert_eq!(scene.done(), ["say Einen Moment."]);
    scene.begins("Bau alles um");
    scene.uses(Activity::Reading);
    scene.wait(17);
    assert_eq!(scene.done(), ["say Ich sehe mir gerade Dateien an."]);
    scene.uses(Activity::Editing);
    scene.wait(32);
    assert_eq!(scene.done(), ["say Ich ändere gerade Dateien."]);
    scene.uses(Activity::Running);
    scene.wait(62);
    assert_eq!(scene.done(), ["say Ich führe gerade einen Befehl aus."]);
    scene.uses(Activity::Other);
    scene.wait(62);
    assert_eq!(scene.done(), ["say Ich bin noch dran."]);
    scene.ends();
    assert_eq!(
        scene.done(),
        ["say Ich bin fertig. Alles Weitere steht im Text."]
    );
    scene.wait(100);
    assert_eq!(scene.done(), NOTHING, "nobody waits any more");
}

#[test]
fn not_every_step_is_told() {
    let mut scene = Scene::started();
    scene.asks("Behebe den Fehler");
    scene.writes("Ich sehe mir den Fehler an.");
    scene.uses(Activity::Reading);
    for step in ["Jetzt der Parser.", "Und nun die Tests."] {
        scene.writes(step);
        scene.uses(Activity::Editing);
    }
    assert_eq!(scene.done(), ["say Ich sehe mir den Fehler an."]);
    // After a long silence one of them is welcome.
    scene.wait(14);
    scene.writes("Es fehlt noch ein Test.");
    scene.uses(Activity::Editing);
    assert_eq!(scene.done(), ["say Es fehlt noch ein Test."]);
    scene.writes("Fast geschafft, noch ein Lauf.");
    scene.uses(Activity::Running);
    // The agent said nothing at the end, so its last note is the best result there is.
    scene.ends();
    assert_eq!(scene.done(), ["say Fast geschafft, noch ein Lauf."]);
    assert_eq!(scene.lines(LiveSpeaker::Agent).len(), 5, "all can be read");
}

#[test]
fn a_long_result_is_cut_and_stays_readable() {
    let mut scene = Scene::started();
    scene.asks("Erklär mir alles");
    scene.uses(Activity::Reading);
    let text = "Dieser Satz ist ungefähr fünfzig Buchstaben lang. ".repeat(40);
    scene.writes(&text);
    let said = scene.done();
    assert!(said.len() > 3, "a long text does not wait for the end");
    assert_eq!(
        said.last().map(String::as_str),
        Some("say Den Rest kannst du im Text lesen.")
    );
    assert!(said.len() < 25, "{}", said.len());
    scene.ends();
    assert_eq!(scene.done(), NOTHING);
    assert_eq!(scene.lines(LiveSpeaker::Agent), [text.trim()]);
}

#[test]
fn messages_without_a_space_between_them_are_kept_apart() {
    let mut scene = Scene::started();
    scene.asks("Was ist los?");
    for delta in [
        "\n\nIch schaue nach.",
        "Ich prüfe z.",
        "B. alle",
        " Projekte.",
    ] {
        scene.writes(delta);
    }
    scene.ends();
    assert_eq!(
        scene.done(),
        ["say Ich schaue nach.", "say Ich prüfe z.B. alle Projekte."]
    );
    assert_eq!(
        scene.lines(LiveSpeaker::Agent),
        ["Ich schaue nach.\n\nIch prüfe z.B. alle Projekte."]
    );
}

#[test]
fn a_chat_that_does_not_react_is_not_waited_for_forever() {
    let mut scene = Scene::started();
    scene.says("Was ist los?");
    scene.wait(61);
    let done = scene.done().concat();
    assert!(done.ends_with("Frag mich bitte noch einmal."), "{done}");
    assert_eq!(scene.shows_working(), Some(false));
}

const FAILED: [&str; 1] = ["say Da ist etwas schiefgegangen. Die Meldung steht im Text."];

#[test]
fn a_failed_turn_is_said_and_the_call_goes_on() {
    let mut scene = Scene::started();
    scene.asks("Was ist los?");
    scene.happens(ChatEvent::Ended {
        error: Some(String::from("quota exceeded")),
    });
    assert_eq!(scene.done(), FAILED);
    assert_eq!(
        scene.lines(LiveSpeaker::Host).last(),
        Some(&"quota exceeded")
    );
    scene.says("Nochmal");
    assert_eq!(scene.done(), ["turn 2", "prompt Nochmal"]);
    scene
        .call
        .not_sent("Nochmal", "The chat is gone.", scene.now);
    assert_eq!(scene.done(), FAILED);
    assert_eq!(scene.shows_working(), Some(false));
}

#[test]
fn a_sentence_waits_while_the_user_speaks() {
    let mut scene = Scene::started();
    scene.asks("Los");
    scene.call.hearing(true, scene.now);
    scene.writes("Alles ist fertig. ");
    scene.wait(5);
    assert_eq!(scene.done(), NOTHING);
    scene.call.hearing(false, scene.now);
    assert_eq!(scene.done(), ["say Alles ist fertig."]);
}

#[test]
fn a_phone_that_returns_sees_the_whole_call_and_hears_the_result() {
    let mut scene = Scene::started();
    scene.asks("Los");
    scene.call.disconnected();
    scene.writes("Der Fehler ist behoben.");
    scene.ends();
    scene.requests(request("r1", true));
    scene.wait(10);
    assert_eq!(scene.done(), NOTHING, "nobody would hear it");
    scene.messages.clear();
    scene.call.reconnected();
    assert_eq!(scene.done(), ["say Der Fehler ist behoben."]);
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
        [
            "started", "line", "line", "line", "request", "state", "state"
        ],
        "at last it speaks"
    );
}

#[test]
fn a_question_that_was_not_heard_takes_no_answer() {
    let mut scene = Scene::started();
    scene.requests(request("r1", true));
    scene.wait(3);
    assert_eq!(scene.asked(), ["r1"]);
    scene.done();
    scene.says_early("Ja");
    assert_eq!(scene.done(), ["turn 1"], "and the agent gets nothing");
    scene.wait(3);
    assert_eq!(scene.asked(), ["r1"], "it is asked again");
    scene.done();
    scene.says("Ja");
    assert!(scene.done().contains(&String::from("answer r1 true")));
}

#[test]
fn an_answer_belongs_to_the_question_the_user_heard() {
    let mut scene = Scene::started();
    scene.requests(request("r1", true));
    scene.wait(3);
    // The phone was away: it heard the question about r1, but its answer comes late.
    scene.call.disconnected();
    scene.call.reconnected();
    scene.requests(request("r2", true));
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
    scene.asks("Los");
    scene.requests(request("r1", true));
    scene.wait(1);
    assert_eq!(scene.asked(), ["r1"]);
    scene.call.hold(true, scene.now);
    scene.done();
    scene.uses(Activity::Running);
    scene.writes("Der Fehler ist behoben.");
    scene.ends();
    scene.wait(60);
    assert_eq!(scene.done(), NOTHING);
    scene.call.hold(false, scene.now);
    assert_eq!(scene.done(), ["say Der Fehler ist behoben."]);
    scene.wait(3);
    assert_eq!(scene.asked(), ["r1"]);
}

#[test]
fn a_user_who_stays_silent_after_interrupting_still_hears_the_result() {
    let mut scene = Scene::started();
    scene.asks("Los");
    scene.uses(Activity::Editing);
    scene.call.interrupt(scene.now);
    scene.writes("Der Fehler ist behoben.");
    scene.ends();
    scene.done();
    scene.wait(8);
    assert_eq!(scene.done(), NOTHING);
    scene.wait(3);
    assert_eq!(scene.done(), ["say Der Fehler ist behoben."]);
}

#[test]
fn a_long_utterance_is_not_cut_off() {
    let mut scene = Scene::started();
    scene.asks("Los");
    scene.writes("Der Fehler");
    for _ in 0..12 {
        scene.call.hearing(true, scene.now);
        scene.wait(5);
    }
    scene.writes(" ist behoben. ");
    assert_eq!(scene.done(), NOTHING);
    // A phone that never says that the user stopped does not silence CresoEdit forever.
    scene.wait(21);
    assert_eq!(scene.done(), ["say Der Fehler ist behoben."]);
}

#[test]
fn a_title_cannot_hide_what_is_asked() {
    let mut scene = Scene::started();
    let mut sly = request("r1", true);
    sly.title = String::from("[Tests](x\n```\n");
    sly.command = false;
    sly.detail = String::from("cargo test (all)");
    scene.requests(sly);
    scene.wait(3);
    let done = scene.done();
    assert!(
        done.contains(&String::from("say cargo test (all).")),
        "{done:?}"
    );
    assert_eq!(done.last().map(String::as_str), Some("say Ist das okay?"));
}

#[test]
fn code_stays_unspoken_when_it_looks_like_a_new_message() {
    let mut scene = Scene::started();
    scene.asks("Zeig es mir");
    for delta in [
        "So geht es:\n```java\nimport java.util.",
        "List;\n```\n",
        "Das war es schon.",
    ] {
        scene.writes(delta);
    }
    scene.ends();
    assert_eq!(
        scene.done(),
        [
            "say So geht es:",
            "say Den Code siehst du im Text.",
            "say Das war es schon."
        ]
    );
}
