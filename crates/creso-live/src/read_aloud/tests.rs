use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{Listener, PlaybackProgress, Reader, ReadingEnd};
use crate::voice::test_server::VoiceServer;
use crate::voice::{VoiceClient, VoiceError};

type TestResult = Result<(), Box<dyn Error>>;
const WAIT: Duration = Duration::from_secs(60);
/// 20 ms of sound.
const SHORT: usize = 960;
/// 20 s of sound, more than is made ahead.
const LONG: usize = 960_000;

#[derive(Debug, PartialEq, Eq)]
enum Heard {
    At(usize, Vec<usize>),
    Sound,
    End(ReadingEnd),
}

struct Ear {
    heard: Sender<Heard>,
    is_gone: Arc<AtomicBool>,
    problem: Option<&'static str>,
}

impl Listener for Ear {
    fn is_wanted(&self) -> bool {
        !self.is_gone.load(Ordering::Acquire)
    }

    fn at(&mut self, sentence: usize, weights: &[usize], tempo: u16) {
        assert_eq!(tempo, 100);
        let _ = self.heard.send(Heard::At(sentence, weights.to_vec()));
    }

    fn sound(&mut self, _: Vec<u8>) -> Result<(), String> {
        let _ = self.heard.send(Heard::Sound);
        self.problem.map_or(Ok(()), |problem| Err(problem.into()))
    }

    fn ended(self: Box<Self>, end: ReadingEnd) {
        let _ = self.heard.send(Heard::End(end));
    }
}

fn ear() -> (Box<Ear>, Receiver<Heard>, Arc<AtomicBool>) {
    let (heard, received) = channel();
    let is_gone = Arc::new(AtomicBool::new(false));
    let ear = Ear {
        heard,
        is_gone: Arc::clone(&is_gone),
        problem: None,
    };
    (Box::new(ear), received, is_gone)
}

fn end_of(heard: &Receiver<Heard>) -> Result<ReadingEnd, Box<dyn Error>> {
    loop {
        if let Heard::End(end) = heard.recv_timeout(WAIT)? {
            return Ok(end);
        }
    }
}

fn voice(server: &VoiceServer) -> impl FnOnce() -> Result<VoiceClient, VoiceError> + 'static {
    let client = VoiceClient::new(server.port, String::from("me"));
    move || Ok(client)
}

#[test]
fn sentences_are_read_in_order_without_code_and_tables() -> TestResult {
    let server = VoiceServer::start("me", SHORT)?;
    let reader = Reader::default();
    let (ear, heard, _) = ear();
    let text = "Die Tests sind grün.\n\n```sh\ncargo test\n```\n| a | b |\n|---|---|\n\nIch habe **nichts** weiter geändert.";
    reader.start((text, "ryan"), 0, voice(&server), ear);
    assert!(matches!(heard.recv_timeout(WAIT)?, Heard::At(0, w) if w.len() == 2));
    assert_eq!(heard.recv_timeout(WAIT)?, Heard::Sound);
    assert_eq!(end_of(&heard)?, ReadingEnd::Done);
    assert!(!reader.is_reading());
    let mut spoken = Vec::new();
    for request in server.requests() {
        let request: Value = serde_json::from_str(&request)?;
        assert_eq!(
            request.get("language").and_then(Value::as_str),
            Some("German")
        );
        assert_eq!(request.get("voice").and_then(Value::as_str), Some("ryan"));
        spoken.extend(
            request
                .get("input")
                .and_then(Value::as_str)
                .map(String::from),
        );
    }
    assert_eq!(
        spoken,
        ["Die Tests sind grün. Ich habe nichts weiter geändert."],
        "in one go, so both have the same intonation"
    );
    Ok(())
}

#[test]
fn the_voice_is_told_the_language_and_addresses_are_named_in_it() -> TestResult {
    for (text, language, spoken) in [
        (
            "Les tests passent, voir https://example.com/a pour la suite.",
            Some("French"),
            "Les tests passent, voir lien pour la suite.",
        ),
        (
            "测试都通过了。详见https://example.com/a。",
            Some("Chinese"),
            "测试都通过了。详见链接。",
        ),
        ("Testy zakończone.", None, "Testy zakończone."),
    ] {
        let server = VoiceServer::start("me", SHORT)?;
        let (ear, heard, _) = ear();
        Reader::default().start((text, "serena"), 0, voice(&server), ear);
        assert_eq!(end_of(&heard)?, ReadingEnd::Done);
        let requests = server.requests();
        let request: Value = serde_json::from_str(requests.first().ok_or("no request")?)?;
        let field = |name| request.get(name).and_then(Value::as_str);
        assert_eq!(field("language"), language, "{text}");
        assert_eq!(field("input"), Some(spoken));
    }
    Ok(())
}

#[test]
fn both_addresses_survive_markdown_cleanup_and_language_detection() {
    let first = "Die Adresse ist 127.0.0.1, der Server hört auf 0.0.0.0.";
    let second = "Der Test ist fertig.";
    let (sentences, language) = super::sentences_of(&format!("{first} {second}"));
    assert_eq!(sentences, [first, second]);
    assert_eq!(language, Some(crate::phrases::Language::German));
}

#[test]
fn a_short_version_keeps_the_reply_language_and_its_own_request() -> TestResult {
    for (text, language, spoken, next) in [
        (
            "5.0.0. Die Tests sind grün.",
            "German",
            "fünf Punkt null Punkt null.",
            "Die Tests sind grün.",
        ),
        (
            "5.0.0. The tests are green.",
            "English",
            "five point zero point zero.",
            "The tests are green.",
        ),
        (
            "5.0.0. Les tests sont terminés.",
            "French",
            "5.0.0.",
            "Les tests sont terminés.",
        ),
    ] {
        let server = VoiceServer::start("me", SHORT)?;
        let (ear, heard, _) = ear();
        Reader::default().start((text, "serena"), 0, voice(&server), ear);
        assert_eq!(end_of(&heard)?, ReadingEnd::Done);
        let requests = server.requests();
        assert_eq!(requests.len(), 2, "{text}");
        for (request, expected) in requests.iter().zip([spoken, next]) {
            let request: Value = serde_json::from_str(request)?;
            let field = |name| request.get(name).and_then(Value::as_str);
            assert_eq!(field("language"), Some(language), "{text}");
            assert_eq!(field("input"), Some(expected), "{text}");
        }
    }
    Ok(())
}

#[test]
fn a_reply_without_text_to_read_starts_no_voice() -> TestResult {
    let reader = Reader::default();
    let (ear, heard, _) = ear();
    let never = || Err(VoiceError::NotReady);
    reader.start(("```\ncode\n```", "serena"), 0, never, ear);
    assert_eq!(
        heard.recv_timeout(WAIT)?,
        Heard::End(ReadingEnd::NothingToSay)
    );
    Ok(())
}

#[test]
fn only_a_little_is_made_ahead_and_stopping_is_quick() -> TestResult {
    let server = VoiceServer::start("me", LONG)?;
    let reader = Reader::default();
    let (ear, heard, _) = ear();
    // Too long for one passage.
    let text = "This is one more sentence. ".repeat(40);
    reader.start((&text, "serena"), 0, voice(&server), ear);
    assert!(matches!(heard.recv_timeout(WAIT)?, Heard::At(0, _)));
    assert_eq!(heard.recv_timeout(WAIT)?, Heard::Sound);
    std::thread::sleep(Duration::from_millis(500));
    assert!(reader.is_reading());
    let stopping = Instant::now();
    reader.stop();
    assert_eq!(end_of(&heard)?, ReadingEnd::Stopped);
    assert!(stopping.elapsed() < Duration::from_secs(10));
    assert_eq!(
        server.requests().len(),
        1,
        "the second one was not needed yet"
    );
    Ok(())
}

#[test]
fn another_reply_takes_over() -> TestResult {
    let server = VoiceServer::start("me", LONG)?;
    let reader = Reader::default();
    let (first, first_heard, _) = ear();
    let (second, second_heard, _) = ear();
    reader.start(
        ("This is the first one.", "serena"),
        0,
        voice(&server),
        first,
    );
    assert!(matches!(first_heard.recv_timeout(WAIT)?, Heard::At(0, _)));
    assert_eq!(first_heard.recv_timeout(WAIT)?, Heard::Sound);
    reader.start(
        ("This is the second one.", "serena"),
        0,
        voice(&server),
        second,
    );
    assert_eq!(end_of(&first_heard)?, ReadingEnd::Stopped);
    assert!(matches!(second_heard.recv_timeout(WAIT)?, Heard::At(0, _)));
    assert_eq!(second_heard.recv_timeout(WAIT)?, Heard::Sound);
    assert!(
        reader.is_reading(),
        "the end of the first one left it alone"
    );
    Ok(())
}

#[test]
fn it_ends_when_the_listener_is_gone() -> TestResult {
    let server = VoiceServer::start("me", LONG)?;
    let reader = Reader::default();
    let (ear, heard, is_gone) = ear();
    reader.start(("This is the first one.", "serena"), 0, voice(&server), ear);
    assert!(matches!(heard.recv_timeout(WAIT)?, Heard::At(0, _)));
    assert_eq!(heard.recv_timeout(WAIT)?, Heard::Sound);
    is_gone.store(true, Ordering::Release);
    assert_eq!(end_of(&heard)?, ReadingEnd::Stopped);
    assert!(!reader.is_reading());
    Ok(())
}

#[test]
fn problems_are_reported() -> TestResult {
    let reader = Reader::default();
    let (no_voice, heard, _) = ear();
    reader.start(
        ("This is a reply.", "serena"),
        0,
        || Err(VoiceError::NotReady),
        no_voice,
    );
    assert!(matches!(end_of(&heard)?, ReadingEnd::Failed(_)));

    let server = VoiceServer::start("me", SHORT)?;
    let (mut no_sound, heard, _) = ear();
    no_sound.problem = Some("no speakers");
    reader.start(("This is a reply.", "serena"), 0, voice(&server), no_sound);
    assert_eq!(end_of(&heard)?, ReadingEnd::Failed("no speakers".into()));
    Ok(())
}

#[test]
fn a_computer_that_cannot_keep_up_says_so() -> TestResult {
    // 200 ms of sound that takes longer than that to make.
    let server = VoiceServer::start_slow("me", 9600, Duration::from_millis(110))?;
    let reader = Reader::default();
    let (ear, heard, _) = ear();
    // One passage, which does not count because it also loads the model, and then single sentences.
    let text = &"This is one more sentence. ".repeat(40);
    reader.start((text, "serena"), 0, voice(&server), ear);
    assert_eq!(end_of(&heard)?, ReadingEnd::TooSlow);
    assert_eq!(server.requests().len(), 4);
    let (ear, heard, _) = self::ear();
    reader.start((text, "serena"), 0, || Err(VoiceError::TooSlow), ear);
    assert_eq!(end_of(&heard)?, ReadingEnd::TooSlow);
    Ok(())
}

#[test]
fn can_resume_from_a_later_sentence_keeping_the_reply_language() -> TestResult {
    let server = VoiceServer::start("me", SHORT)?;
    let reader = Reader::default();
    let (ear, heard, _) = ear();
    let text = "Der erste Satz ist Deutsch. Der zweite Satz auch. Der dritte Satz kommt am Ende.";
    reader.start((text, "ryan"), 2, voice(&server), ear);
    assert!(matches!(heard.recv_timeout(WAIT)?, Heard::At(2, w) if w.len() == 1));
    assert_eq!(heard.recv_timeout(WAIT)?, Heard::Sound);
    assert_eq!(end_of(&heard)?, ReadingEnd::Done);
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    let request: Value = serde_json::from_str(requests.first().ok_or("no request")?)?;
    assert_eq!(
        request.get("language").and_then(Value::as_str),
        Some("German")
    );
    assert_eq!(
        request.get("input").and_then(Value::as_str),
        Some("Der dritte Satz kommt am Ende.")
    );
    // Past the end finishes immediately without calling the voice.
    let (ear, heard, _) = self::ear();
    reader.start((text, "ryan"), 99, || Err(VoiceError::NotReady), ear);
    assert_eq!(end_of(&heard)?, ReadingEnd::Done);
    Ok(())
}

#[test]
fn playback_progress_maps_played_bytes_to_sentences() {
    let mut progress = PlaybackProgress::default();
    assert_eq!(progress.sentence_at(0), None);
    progress.mark(0, &[50, 50, 50, 50]);
    progress.sound(400_000);
    progress.mark(4, &[100, 100]);
    progress.sound(200_000);
    progress.finish_stream();

    assert_eq!(progress.sentence_at(0), Some(0));
    assert_eq!(progress.sentence_at(110_000), Some(1));
    assert_eq!(progress.sentence_at(250_000), Some(2));
    assert_eq!(progress.sentence_at(390_000), Some(3));
    assert_eq!(progress.sentence_at(400_000), Some(4));
    assert_eq!(progress.sentence_at(550_000), Some(5));
}
