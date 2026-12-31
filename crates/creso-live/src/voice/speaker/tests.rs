use std::sync::mpsc;
use std::time::Duration;

use super::{Speaker, VoiceEvent};
use crate::phrases::Language;
use crate::voice::test_server::VoiceServer;
use crate::voice::{VoiceClient, VoiceError};

type Failure = Box<dyn std::error::Error>;
const WAIT: Duration = Duration::from_secs(60);

#[test]
fn a_repeating_number_is_stopped_and_the_next_sentence_plays() -> Result<(), Failure> {
    // Alternate two syllables with distinct gaps and slightly different loudness on each pass.
    let mut sound = Vec::new();
    for volume in 30_i16..50 {
        for (samples, level) in [(4800, 100), (2400, 0), (6000, 60), (1200, 0)] {
            sound.extend((volume * level).to_le_bytes().repeat(samples));
        }
    }
    let server = VoiceServer::recorded(sound)?;
    let client = VoiceClient::new(server.port, String::from("me"));
    let (events, seen) = mpsc::channel();
    let speaker = Speaker::new(
        String::from("serena"),
        Language::English,
        move || Ok(client),
        move |event| {
            let _ = events.send(event);
        },
    )?;
    speaker.say(0, "5.0.0, ".repeat(32), true);
    speaker.say(0, String::from("All tests passed."), true);
    drop(speaker);
    let mut played = Vec::new();
    let mut bytes = 0;
    for event in seen {
        match event {
            VoiceEvent::Sound { pcm, .. } => bytes += pcm.len(),
            VoiceEvent::Spoken { .. } => played.push(std::mem::take(&mut bytes)),
            _ => {}
        }
    }
    assert!(
        matches!(played.as_slice(), [144_000..=192_000, 4800]),
        "{played:?}"
    );
    let requests = server.requests();
    for (request, prefix) in requests
        .iter()
        .zip(["five point zero point zero,", "All tests passed."])
    {
        let body: serde_json::Value = serde_json::from_str(request)?;
        assert!(
            body.get("input")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|s| s.starts_with(prefix))
        );
    }
    assert_eq!(requests.len(), 2);
    Ok(())
}

#[test]
fn sentences_are_spoken_in_order_and_old_ones_skipped() -> Result<(), Failure> {
    let server = VoiceServer::start("me", 960)?;
    let client = VoiceClient::new(server.port, String::from("me"));
    let (events, seen) = mpsc::channel();
    let speaker = Speaker::new(
        String::from("serena"),
        Language::German,
        move || Ok(client),
        move |event| {
            let _ = events.send(event);
        },
    )?;
    assert_eq!(seen.recv_timeout(WAIT)?, VoiceEvent::Ready);
    speaker.begin(2);
    speaker.say(1, String::from("Old"), false);
    speaker.say(2, String::from("New"), false);
    assert_eq!(seen.recv_timeout(WAIT)?, VoiceEvent::Spoken { turn: 1 });
    assert!(matches!(
        seen.recv_timeout(WAIT)?,
        VoiceEvent::Sound { turn: 2, .. }
    ));
    assert_eq!(seen.recv_timeout(WAIT)?, VoiceEvent::Spoken { turn: 2 });
    assert_eq!(server.requests().len(), 1);
    Ok(())
}

/// What a voice that needs `work` for 100 ms of sound reports for this many sentences.
fn events_of(sentences: usize, work: Duration, speed: f64) -> Result<Vec<VoiceEvent>, Failure> {
    let server = VoiceServer::start_slow("me", 9600, work)?;
    let mut client = VoiceClient::new(server.port, String::from("me"));
    client.speed = Some(speed);
    let (events, seen) = mpsc::channel();
    let speaker = Speaker::new(
        String::from("serena"),
        Language::German,
        move || Ok(client),
        move |event| {
            let _ = events.send(event);
        },
    )?;
    for _ in 0..sentences {
        speaker.say(0, String::from("Hello"), false);
    }
    drop(speaker);
    Ok(seen.iter().collect())
}

/// The texts that the voice is asked for when it gets `sentences` while it still speaks a first one.
fn asked_for(sentences: &[(u32, &str, bool)], speed: f64) -> Result<Vec<String>, Failure> {
    // The first one takes long enough for the others to arrive, and plays for a second.
    let server = VoiceServer::start_slow("me", 48_000, Duration::from_millis(20))?;
    let mut client = VoiceClient::new(server.port, String::from("me"));
    client.speed = Some(speed);
    let (events, seen) = mpsc::channel();
    let speaker = Speaker::new(
        String::from("serena"),
        Language::German,
        move || Ok(client),
        move |event| {
            let _ = events.send(event);
        },
    )?;
    speaker.say(0, String::from("First."), true);
    while !matches!(seen.recv_timeout(WAIT)?, VoiceEvent::Sound { .. }) {}
    for (turn, text, joins) in sentences {
        speaker.say(*turn, String::from(*text), *joins);
    }
    drop(speaker);
    let spoken = seen
        .iter()
        .filter(|event| matches!(event, VoiceEvent::Spoken { .. }));
    assert_eq!(spoken.count(), sentences.len() + 1);
    let mut texts = Vec::new();
    for request in server.requests() {
        let request: serde_json::Value = serde_json::from_str(&request)?;
        let text = request.get("input").and_then(serde_json::Value::as_str);
        texts.push(text.unwrap_or_default().to_owned());
    }
    Ok(texts)
}

#[test]
fn what_waits_is_spoken_in_one_go() -> Result<(), Failure> {
    let reply = [(0, "Second.", true), (0, "Third.", true)];
    assert_eq!(asked_for(&reply, 18.0)?, ["First.", "Second. Third."]);
    // A slow voice would be silent until all of it is made.
    assert_eq!(asked_for(&reply, 1.2)?, ["First.", "Second.", "Third."]);
    // A command to allow is read by itself, and another turn is skipped.
    let mixed = [
        (0, "Second.", true),
        (0, "Run ls.", false),
        (0, "Okay?", false),
        (0, "Third.", true),
        (1, "Old.", true),
    ];
    assert_eq!(
        asked_for(&mixed, 18.0)?,
        ["First.", "Second.", "Run ls.", "Okay?", "Third."]
    );
    Ok(())
}

#[test]
fn a_turn_that_ends_while_sentences_are_collected_is_not_spoken() -> Result<(), Failure> {
    // Ten seconds of sound, so the next sentences are collected for six.
    let server = VoiceServer::start("me", 480_000)?;
    let mut client = VoiceClient::new(server.port, String::from("me"));
    client.speed = Some(18.0);
    let (events, seen) = mpsc::channel();
    let speaker = Speaker::new(
        String::from("serena"),
        Language::German,
        move || Ok(client),
        move |event| {
            let _ = events.send(event);
        },
    )?;
    speaker.say(0, String::from("First."), true);
    while seen.recv_timeout(WAIT)? != (VoiceEvent::Spoken { turn: 0 }) {}
    speaker.say(0, String::from("Second."), true);
    speaker.say(0, String::from("Third."), true);
    std::thread::sleep(Duration::from_millis(200));
    speaker.begin(1);
    for _ in 0..2 {
        assert_eq!(seen.recv_timeout(WAIT)?, VoiceEvent::Spoken { turn: 0 });
    }
    assert_eq!(server.requests().len(), 1);
    Ok(())
}

#[test]
fn a_slow_voice_speaks_in_whole_sentences() -> Result<(), Failure> {
    // Too few to change the speed, which a busy computer would do.
    let events = events_of(2, Duration::from_millis(75), 1.2)?;
    let whole: Vec<usize> = events
        .iter()
        .filter_map(|event| match event {
            VoiceEvent::Sound { pcm, .. } => Some(pcm.len()),
            _ => None,
        })
        .collect();
    assert_eq!(whole, [9600; 2]);
    assert_eq!(events.last(), Some(&VoiceEvent::Spoken { turn: 0 }));
    Ok(())
}

#[test]
fn a_voice_that_stays_too_slow_says_so() -> Result<(), Failure> {
    let events = events_of(4, Duration::from_millis(200), 3.0)?;
    assert_eq!(events.last(), Some(&VoiceEvent::TooSlow));
    Ok(())
}

#[test]
fn a_computer_that_is_too_slow_says_so_before_it_speaks() -> Result<(), Failure> {
    let (events, seen) = mpsc::channel();
    let _speaker = Speaker::new(
        String::from("serena"),
        Language::German,
        || Err(VoiceError::TooSlow),
        move |event| {
            let _ = events.send(event);
        },
    )?;
    assert_eq!(seen.recv_timeout(WAIT)?, VoiceEvent::TooSlow);
    assert!(seen.recv_timeout(WAIT).is_err());
    Ok(())
}

#[test]
fn a_voice_that_does_not_start_is_reported() -> Result<(), Failure> {
    let (events, seen) = mpsc::channel();
    let _speaker = Speaker::new(
        String::from("serena"),
        Language::German,
        || Err(VoiceError::NotReady),
        move |event| {
            let _ = events.send(event);
        },
    )?;
    assert!(matches!(seen.recv_timeout(WAIT)?, VoiceEvent::Failed(_)));
    Ok(())
}
