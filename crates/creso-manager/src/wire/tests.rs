use std::error::Error;

use proptest::prelude::*;
use serde_json::{Value, json};

use super::{Attachments, Bye, Frame, MAX_MESSAGE_BYTES, WireError, encode, read};
use crate::greeting::Greeting;
use crate::jobs::{Work, WorkReport};

type TestResult = Result<(), Box<dyn Error>>;

fn read_all(mut bytes: &[u8]) -> Result<Vec<Frame>, WireError> {
    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    runtime.block_on(async {
        let mut frames = Vec::new();
        while let Some(frame) = read(&mut bytes).await? {
            frames.push(frame);
        }
        Ok(frames)
    })
}

fn framed(json: &str) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut bytes = u32::try_from(json.len())?.to_be_bytes().to_vec();
    bytes.extend_from_slice(json.as_bytes());
    Ok(bytes)
}

/// Messages as version 1 writes them. Greeting, handover, and goodbye must stay readable forever.
#[test]
fn version_1_keeps_its_form() -> TestResult {
    let samples = [
        (
            r#"{"type":"hello","protocol":1,"release":"4.6.0","can":["chats"]}"#,
            Frame::Hello(Greeting {
                protocol: 1,
                release: String::from("4.6.0"),
                can: vec![String::from("chats")],
                program: None,
            }),
        ),
        (r#"{"type":"hand_over"}"#, Frame::HandOver),
        (r#"{"type":"stop_work"}"#, Frame::StopWork),
        (
            r#"{"type":"waiting","work":[{"kind":"answer","title":"Fix it"}],"total":1}"#,
            Frame::Waiting(WorkReport {
                work: vec![Work::new("answer", "Fix it")],
                total: 1,
            }),
        ),
        (r#"{"type":"take_over"}"#, Frame::TakeOver),
        (
            r#"{"type":"bye","reason":"update_needed"}"#,
            Frame::Bye {
                reason: Bye::UpdateNeeded,
            },
        ),
        (
            r#"{"type":"bye","reason":"handed_over"}"#,
            Frame::Bye {
                reason: Bye::HandedOver,
            },
        ),
        (
            r#"{"type":"piece","message":3,"attachment":0,"data":"AAE="}"#,
            Frame::Piece {
                message: 3,
                attachment: 0,
                data: String::from("AAE="),
            },
        ),
        (
            r#"{"type":"message","body":{"a":1},"attachments":{"message":3,"count":1}}"#,
            Frame::Message {
                body: json!({"a": 1}),
                attachments: Some(Attachments {
                    message: 3,
                    count: 1,
                }),
            },
        ),
    ];
    for (json, frame) in samples {
        assert_eq!(encode(&frame)?, framed(json)?, "{json}");
        assert_eq!(read_all(&framed(json)?)?, [frame], "{json}");
    }
    Ok(())
}

#[test]
fn unknown_additions_are_ignored() -> TestResult {
    let samples = [
        (r#"{"type":"dance","steps":[1,{"a":2}]}"#, Frame::Unknown),
        (
            r#"{"type":"hello","protocol":2,"release":"5.0.0","mood":{"good":true}}"#,
            Frame::Hello(Greeting {
                protocol: 2,
                release: String::from("5.0.0"),
                can: Vec::new(),
                program: None,
            }),
        ),
        (
            r#"{"type":"bye","reason":"tired","since":1}"#,
            Frame::Bye { reason: Bye::Other },
        ),
    ];
    for (json, frame) in samples {
        assert_eq!(read_all(&framed(json)?)?, [frame], "{json}");
    }
    Ok(())
}

#[test]
fn bad_messages_are_errors() -> TestResult {
    let too_long = u32::try_from(MAX_MESSAGE_BYTES + 1)?.to_be_bytes();
    assert!(matches!(read_all(&too_long), Err(WireError::TooLong(_))));
    assert!(matches!(read_all(&[0, 0]), Err(WireError::CutOff)));
    let mut whole = framed(r#"{"type":"take_over"}"#)?;
    whole.pop();
    assert!(matches!(read_all(&whole), Err(WireError::CutOff)));
    let nested = "[".repeat(100_000);
    for json in [
        "",
        "nonsense",
        "[1]",
        r#"{"type":"hello"}"#,
        "\u{0}",
        &nested,
    ] {
        let result = read_all(&framed(json)?);
        assert!(matches!(result, Err(WireError::Invalid(_))), "{json:.20}");
    }
    let long = Frame::Message {
        body: Value::String("x".repeat(MAX_MESSAGE_BYTES)),
        attachments: None,
    };
    assert!(matches!(encode(&long), Err(WireError::TooLong(_))));
    Ok(())
}

proptest! {
    /// Whatever arrives, reading it ends with messages or an error.
    #[test]
    fn any_bytes_can_be_read(bytes in proptest::collection::vec(any::<u8>(), 0..200)) {
        let _ = read_all(&bytes);
    }

    #[test]
    fn messages_come_back_in_order(texts in proptest::collection::vec(".*", 0..8)) {
        let mut bytes = Vec::new();
        let mut frames = Vec::new();
        for text in texts {
            let frame = Frame::Message { body: Value::String(text), attachments: None };
            bytes.extend(encode(&frame).map_err(|err| TestCaseError::fail(err.to_string()))?);
            frames.push(frame);
        }
        let read = read_all(&bytes).map_err(|err| TestCaseError::fail(err.to_string()))?;
        prop_assert_eq!(read, frames);
    }
}
