use std::time::Duration;

use serde_json::{Value, json};

use super::{Generated, VoiceClient};
use crate::phrases::Language;
use crate::voice::VoiceError;
use crate::voice::passage::Passage;
use crate::voice::tempo::Tempo;
use crate::voice::test_server::VoiceServer;

type Failure = Box<dyn std::error::Error>;

#[test]
fn only_the_program_that_was_started_counts_as_ready() -> std::io::Result<()> {
    let server = VoiceServer::start("me", 1000)?;
    assert!(VoiceClient::new(server.port, String::from("me")).is_ready());
    assert!(!VoiceClient::new(server.port, String::from("other")).is_ready());
    Ok(())
}

#[test]
fn sound_arrives_and_can_be_stopped() -> Result<(), Box<dyn std::error::Error>> {
    let server = VoiceServer::start("me", 48_000)?;
    let client = VoiceClient::new(server.port, String::from("me"));
    let mut played = 0;
    let made = client.speak(
        &Passage::new("Hallo"),
        "serena",
        Some(Language::German),
        Tempo::NORMAL,
        |sound| {
            played += sound.len();
            true
        },
    )?;
    assert_eq!(played, 48_000);
    assert_eq!(made.sound, Duration::from_secs(1));
    let mut calls = 0;
    client.speak(
        &Passage::new("Hallo"),
        "serena",
        None,
        Tempo::NORMAL,
        |_| {
            calls += 1;
            false
        },
    )?;
    assert_eq!(calls, 1);
    let requests = server.requests();
    let request: Value = serde_json::from_str(requests.first().ok_or("no request")?)?;
    assert_eq!(request.get("voice"), Some(&json!("serena")));
    assert_eq!(request.get("language"), Some(&json!("German")));
    assert_eq!(request.get("max_new_tokens"), Some(&json!(36)));
    assert_eq!(request.get("seed"), Some(&json!(7)));
    assert_eq!(request.get("temperature"), Some(&json!(0.5)));
    assert_eq!(request.get("subtalker_temperature"), Some(&json!(0.5)));
    let request: Value = serde_json::from_str(requests.get(1).ok_or("no request")?)?;
    assert_eq!(request.get("language"), None);
    Ok(())
}

#[test]
fn a_sentence_of_syllables_may_take_as_long_as_it_needs() -> Result<(), Failure> {
    let server = VoiceServer::start("me", 480)?;
    let client = VoiceClient::new(server.port, String::from("me"));
    let texts = [
        "测".repeat(50),
        "あ".repeat(50),
        "네".repeat(50),
        "a".repeat(50),
    ];
    for text in &texts {
        client.speak(&Passage::new(text), "serena", None, Tempo::NORMAL, |_| true)?;
    }
    let mut seconds = Vec::new();
    for request in server.requests() {
        let request: Value = serde_json::from_str(&request)?;
        let tokens = request.get("max_new_tokens").and_then(Value::as_u64);
        seconds.push(tokens.ok_or("no limit")? / 12);
    }
    // At most two characters per second, as slow as in the sample recordings.
    assert_eq!(seconds, [31, 31, 31, 10]);
    Ok(())
}

#[test]
fn a_faster_voice_makes_less_sound_from_the_same_work() -> Result<(), Failure> {
    let server = VoiceServer::start("me", 48_000)?;
    let client = VoiceClient::new(server.port, String::from("me"));
    let mut played = 0;
    let made = client.speak(
        &Passage::new("Hallo"),
        "serena",
        None,
        Tempo::new(200),
        |sound| {
            played += sound.len();
            true
        },
    )?;
    assert_eq!(played, 24_000);
    assert_eq!(made.sound, Duration::from_secs(1));
    Ok(())
}

#[test]
fn a_limited_measurement_counts_whole_pieces_only() -> Result<(), Failure> {
    // Pieces of 100 ms every 80 ms or a little later.
    let server = VoiceServer::start_slow("me", 48_000, Duration::from_millis(80))?;
    let client = VoiceClient::new(server.port, String::from("me"));
    let made = client.measure("Hallo", Duration::from_millis(300))?;
    assert!(made.took <= Duration::from_millis(300), "{made:?}");
    assert!(made.sound >= Duration::from_millis(100), "{made:?}");
    assert!(made.sound <= Duration::from_millis(300), "{made:?}");
    Ok(())
}

#[test]
fn a_voice_that_does_not_get_ready_with_a_sentence_is_too_slow() -> Result<(), Failure> {
    let server = VoiceServer::start_slow("me", 9600, Duration::from_millis(900))?;
    let mut client = VoiceClient::new(server.port, String::from("me"));
    client.agent = super::agent(Duration::from_millis(200));
    let made = client.speak(
        &Passage::new("Hallo"),
        "serena",
        Some(Language::German),
        Tempo::NORMAL,
        |_| true,
    );
    assert!(matches!(made, Err(VoiceError::TooSlow)), "{made:?}");
    drop(server);
    client.base = String::from("http://127.0.0.1:1");
    let made = client.speak(
        &Passage::new("Hallo"),
        "serena",
        Some(Language::German),
        Tempo::NORMAL,
        |_| true,
    );
    assert!(matches!(made, Err(VoiceError::Request(_))), "{made:?}");
    Ok(())
}

#[test]
fn speed_compares_sound_with_work() {
    let made = Generated {
        sound: Duration::from_secs(3),
        took: Duration::from_secs(2),
    };
    assert!((made.speed() - 1.5).abs() < 0.001);
}

#[test]
fn expanded_lists_fit_and_cancellation_stops_the_rest() -> Result<(), Failure> {
    let server = VoiceServer::start("me", 4800)?;
    let client = VoiceClient::new(server.port, String::from("me"));
    let passage = Passage::new(&"5.0.0, ".repeat(32));
    for wanted in [false, true] {
        client.speak(
            &passage,
            "serena",
            Some(Language::English),
            Tempo::NORMAL,
            |_| wanted,
        )?;
        if !wanted {
            assert_eq!(server.requests().len(), 1);
        }
    }
    let mut parts = Vec::new();
    for request in server.requests().iter().skip(1) {
        let value: Value = serde_json::from_str(request)?;
        let text = value
            .get("input")
            .and_then(Value::as_str)
            .ok_or("no input")?;
        assert!(text.chars().count() <= super::LONGEST);
        parts.push(text.to_owned());
    }
    assert_eq!(
        parts.join(" ").trim(),
        "five point zero point zero, ".repeat(32).trim()
    );
    Ok(())
}
