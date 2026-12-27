use std::sync::mpsc;
use std::time::Duration;

use super::{Speaker, VoiceEvent};
use crate::phrases::Language;
use crate::voice::test_server::VoiceServer;
use crate::voice::{VoiceClient, VoiceError};

type Failure = Box<dyn std::error::Error>;
const WAIT: Duration = Duration::from_secs(10);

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
    speaker.say(1, String::from("Old"));
    speaker.say(2, String::from("New"));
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
        speaker.say(0, String::from("Hello"));
    }
    drop(speaker);
    Ok(seen.iter().collect())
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
