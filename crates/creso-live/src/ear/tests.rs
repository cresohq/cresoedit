use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use super::{Ear, LIMIT, MOST_BYTES, Recognize};
use crate::session::Input;

type Failure = Box<dyn std::error::Error>;

/// Counts the samples, and fails for a single one.
struct Counter;

impl Recognize for Counter {
    fn prepare(&self) {}

    fn recognize(&self, samples: &[i16]) -> Result<String, String> {
        match samples {
            [_] => Err(String::from("too short")),
            _ => Ok(format!("{samples:?}")),
        }
    }

    fn release(&self) {}
}

fn ear() -> Result<(Ear, Receiver<Input>), Failure> {
    let (inputs, received) = channel();
    Ok((Ear::start(Box::new(Counter), inputs)?, received))
}

fn understood(received: &Receiver<Input>) -> Result<(u32, Option<String>), Failure> {
    match received.recv_timeout(Duration::from_secs(60))? {
        Input::Understood { line, text } => Ok((line, text)),
        _ => Err("something else happened".into()),
    }
}

#[test]
fn a_sentence_is_written_down_from_all_its_pieces() -> Result<(), Failure> {
    let (mut ear, received) = ear()?;
    ear.add(&[9, 9]);
    ear.clear();
    ear.add(&[1, 0]);
    ear.add(&[255, 255]);
    let recording = ear.take().ok_or("there is sound")?;
    assert_eq!(recording.limit(), LIMIT);
    ear.write_down(4, recording);
    assert_eq!(understood(&received)?, (4, Some(String::from("[1, -1]"))));
    assert!(ear.take().is_none(), "it was taken already");
    Ok(())
}

#[test]
fn a_model_that_keeps_failing_is_not_asked_any_more() -> Result<(), Failure> {
    let (mut ear, received) = ear()?;
    for sound in [&[1, 0][..], &[1, 0, 1, 0], &[1, 0], &[1, 0]] {
        ear.add(sound);
        let recording = ear.take().ok_or("it failed once in a row at most")?;
        ear.write_down(1, recording);
        assert_eq!(understood(&received)?.1.is_some(), sound.len() == 4);
    }
    ear.add(&[1, 0, 1, 0]);
    assert!(ear.take().is_none());
    Ok(())
}

#[test]
fn an_endless_recording_is_dropped_as_a_whole() -> Result<(), Failure> {
    let (mut ear, _received) = ear()?;
    ear.add(&vec![0; MOST_BYTES]);
    ear.add(&[1, 0]);
    ear.add(&[1, 0]);
    assert!(ear.take().is_none());
    ear.add(&[1, 0]);
    assert!(ear.take().is_some());
    Ok(())
}
