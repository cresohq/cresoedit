use std::error::Error;
use std::sync::Arc;

use proptest::prelude::*;
use serde_json::{Value, json};

use super::{MAX_WAITING_BYTES, Next, Outbox, SendError};
use crate::inbox::{Inbox, Message};
use crate::wire::{Bye, Frame, MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS, PIECE_BYTES, WireError};

type TestResult = Result<(), Box<dyn Error>>;

/// What the other side would get, in order, until nothing is left.
fn sent(outbox: &Outbox) -> Result<Vec<Frame>, Box<dyn Error>> {
    let mut frames = Vec::new();
    loop {
        let next = outbox.state().next();
        let Some(Next::Write(bytes)) = next else {
            return Ok(frames);
        };
        let json = bytes.get(4..).ok_or("no length")?;
        frames.push(serde_json::from_slice(json)?);
    }
}

fn received(frames: Vec<Frame>) -> Result<Vec<Message>, WireError> {
    let mut inbox = Inbox::default();
    let mut messages = Vec::new();
    for frame in frames {
        match frame {
            Frame::Piece {
                message,
                attachment,
                data,
            } => inbox.piece(message, attachment, &data)?,
            Frame::Message { body, attachments } => {
                messages.push(inbox.message(body, attachments)?);
            }
            _ => return Err(WireError::Unexpected("neither piece nor message")),
        }
    }
    Ok(messages)
}

#[test]
fn a_full_queue_refuses_and_tells_when_there_is_room() -> TestResult {
    let outbox = Outbox::default();
    let megabyte = Value::String("x".repeat(1024 * 1024));
    let mut accepted = 0;
    let refused = loop {
        match outbox.push(megabyte.clone(), Vec::new()) {
            Ok(()) => accepted += 1,
            Err(err) => break err,
        }
    };
    assert!(matches!(refused, SendError::Full));
    assert_eq!(accepted, MAX_WAITING_BYTES / (1024 * 1024) - 1);
    assert!(outbox.state().message_bytes <= MAX_WAITING_BYTES);
    for _ in 0..accepted {
        assert!(matches!(outbox.state().next(), Some(Next::Write(_))));
    }
    assert_eq!(outbox.state().next(), Some(Next::Room));
    assert_eq!(outbox.state().next(), None, "said once");
    assert_eq!(outbox.state().message_bytes, 0);
    outbox.push(megabyte, Vec::new())?;
    Ok(())
}

#[test]
fn attachments_have_limits_of_their_own() -> TestResult {
    let outbox = Outbox::default();
    let half: Arc<[u8]> = vec![0; MAX_ATTACHMENT_BYTES / 2 + 1].into();
    let both = vec![Arc::clone(&half), Arc::clone(&half)];
    let result = outbox.push(json!(1), both);
    assert!(matches!(result, Err(SendError::Invalid(_))));
    let many = vec![Arc::from([0_u8].as_slice()); MAX_ATTACHMENTS + 1];
    let result = outbox.push(json!(1), many);
    assert!(matches!(result, Err(SendError::Invalid(_))));
    outbox.push(json!(1), vec![Arc::clone(&half)])?;
    let result = outbox.push(json!(2), vec![half]);
    assert!(matches!(result, Err(SendError::Full)));
    outbox.push(json!(3), Vec::new())?;
    Ok(())
}

#[test]
fn messages_get_in_between_the_pieces() -> TestResult {
    let outbox = Outbox::default();
    let data: Arc<[u8]> = vec![7; PIECE_BYTES * 4].into();
    outbox.push(json!("large"), vec![data])?;
    outbox.push(json!("small"), Vec::new())?;
    let bodies: Vec<_> = received(sent(&outbox)?)?
        .into_iter()
        .map(|message| message.body)
        .collect();
    assert_eq!(bodies, [json!("small"), json!("large")]);
    Ok(())
}

#[test]
fn the_end_comes_after_what_waits() -> TestResult {
    let outbox = Outbox::default();
    outbox.push(json!(1), Vec::new())?;
    outbox.end(Some(Bye::HandedOver));
    outbox.end(None);
    let late = outbox.push(json!(2), Vec::new());
    assert!(matches!(late, Err(SendError::Closed)));
    let frames = sent(&outbox)?;
    assert_eq!(frames.len(), 2);
    assert_eq!(
        frames.last(),
        Some(&Frame::Bye {
            reason: Bye::HandedOver
        })
    );
    assert_eq!(outbox.state().next(), Some(Next::End));
    Ok(())
}

proptest! {
    // Every case encodes a few megabytes.
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn attachments_arrive_unchanged(
        sizes in proptest::collection::vec(0..PIECE_BYTES * 2 + 2, 0..4),
        messages in 1..4_usize,
    ) {
        let outbox = Outbox::default();
        let attachments: Vec<Arc<[u8]>> = sizes
            .iter()
            .zip(1_u8..)
            .map(|(&size, byte)| vec![byte; size].into())
            .collect();
        for number in 0..messages {
            outbox
                .push(json!(number), attachments.clone())
                .map_err(|err| TestCaseError::fail(err.to_string()))?;
        }
        let frames = sent(&outbox).map_err(|err| TestCaseError::fail(err.to_string()))?;
        let got = received(frames).map_err(|err| TestCaseError::fail(err.to_string()))?;
        prop_assert_eq!(got.len(), messages);
        for (number, message) in got.iter().enumerate() {
            prop_assert_eq!(&message.body, &json!(number));
            prop_assert_eq!(message.attachments.len(), attachments.len());
            for (got, sent) in message.attachments.iter().zip(&attachments) {
                prop_assert!(got.as_slice() == sent.as_ref());
            }
        }
        prop_assert_eq!(outbox.state().large_bytes, 0);
        prop_assert_eq!(outbox.state().message_bytes, 0);
    }
}
