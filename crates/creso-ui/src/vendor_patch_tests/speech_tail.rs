//! Tests of the `SpeechState::stop_tail` patch in `kit/creso-kit-component`.
//!
//! Local Whisper dictation keeps the microphone open for a moment after the user stops, so a
//! word that is still fading out reaches the recognizer instead of being cut off.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use creso_kit::component::speech::{
    AudioFormat, AudioInput, AudioSink, RecognitionSession, SpeechError, SpeechRecognizer,
    SpeechSink, SpeechState, SpeechStatus,
};
use creso_kit::{App, AppContext as _, Entity, Subscription, TestAppContext};

const TAIL: Duration = Duration::from_millis(300);

#[derive(Default)]
struct Recorded {
    samples: usize,
    finished: bool,
}

#[derive(Clone, Default)]
pub(super) struct Recognizer(Rc<RefCell<Recorded>>);

struct Session(Rc<RefCell<Recorded>>);

impl SpeechRecognizer for Recognizer {
    fn start(
        &self,
        sink: SpeechSink,
        cx: &mut App,
    ) -> Result<Box<dyn RecognitionSession>, SpeechError> {
        *self.0.borrow_mut() = Recorded::default();
        sink.ready(cx);
        Ok(Box::new(Session(self.0.clone())))
    }
}

impl RecognitionSession for Session {
    fn push_audio(&mut self, samples: &[i16], _: &mut App) {
        self.0.borrow_mut().samples += samples.len();
    }

    fn finish(&mut self, _: &mut App) {
        self.0.borrow_mut().finished = true;
    }
}

#[derive(Clone, Default)]
pub(super) struct Input {
    sink: Rc<RefCell<Option<AudioSink>>>,
    capturing: Rc<RefCell<bool>>,
}

impl AudioInput for Input {
    fn start(
        &self,
        _: AudioFormat,
        sink: AudioSink,
        _: &mut App,
    ) -> Result<Subscription, SpeechError> {
        *self.sink.borrow_mut() = Some(sink);
        *self.capturing.borrow_mut() = true;
        let capturing = self.capturing.clone();
        Ok(Subscription::new(move || *capturing.borrow_mut() = false))
    }
}

pub(super) fn started(
    tail: Duration,
    cx: &mut TestAppContext,
) -> (Entity<SpeechState>, Recognizer, Input) {
    let recognizer = Recognizer::default();
    let input = Input::default();
    let state = cx.update(|cx| {
        cx.new(|cx| {
            SpeechState::new(cx)
                .recognizer(recognizer.clone())
                .input(input.clone())
                .stop_timeout(Duration::from_secs(5))
                .stop_tail(tail)
        })
    });
    state.update(cx, SpeechState::start);
    cx.run_until_parked();
    (state, recognizer, input)
}

fn push(input: &Input, samples: usize, cx: &TestAppContext) {
    push_samples(input, vec![1; samples], cx);
}

/// Hands `samples` to the state as if the microphone delivered them.
pub(super) fn push_samples(input: &Input, samples: Vec<i16>, cx: &TestAppContext) {
    let sink = input.sink.borrow().clone();
    cx.update(|cx| {
        if let Some(sink) = sink {
            sink.push(samples, cx);
        }
    });
    cx.run_until_parked();
}

#[creso_kit::test]
fn audio_during_the_tail_reaches_the_recognizer(cx: &mut TestAppContext) {
    let (state, recognizer, input) = started(TAIL, cx);
    push(&input, 160, cx);
    state.update(cx, SpeechState::stop);
    cx.run_until_parked();

    assert_eq!(
        state.read_with(cx, |state, _| state.status()),
        SpeechStatus::Stopping
    );
    assert!(
        *input.capturing.borrow(),
        "the microphone stays open for the tail"
    );
    assert!(!recognizer.0.borrow().finished);
    push(&input, 80, cx);
    assert_eq!(recognizer.0.borrow().samples, 240);

    cx.executor().advance_clock(TAIL);
    cx.run_until_parked();
    assert!(!*input.capturing.borrow(), "capture ends after the tail");
    assert!(recognizer.0.borrow().finished);
    push(&input, 80, cx);
    assert_eq!(recognizer.0.borrow().samples, 240, "nothing after the tail");
}

#[creso_kit::test]
fn without_a_tail_stop_finishes_at_once(cx: &mut TestAppContext) {
    let (state, recognizer, input) = started(Duration::ZERO, cx);
    push(&input, 160, cx);
    state.update(cx, SpeechState::stop);
    cx.run_until_parked();
    assert!(!*input.capturing.borrow());
    assert!(recognizer.0.borrow().finished);
    push(&input, 80, cx);
    assert_eq!(recognizer.0.borrow().samples, 160);
}

#[creso_kit::test]
fn cancelling_during_the_tail_ends_the_session(cx: &mut TestAppContext) {
    let (state, recognizer, input) = started(TAIL, cx);
    state.update(cx, SpeechState::stop);
    state.update(cx, SpeechState::cancel);
    cx.run_until_parked();
    assert_eq!(
        state.read_with(cx, |state, _| state.status()),
        SpeechStatus::Idle
    );
    assert!(!*input.capturing.borrow());
    cx.executor().advance_clock(TAIL);
    cx.run_until_parked();
    assert!(
        !recognizer.0.borrow().finished,
        "a cancelled take is not transcribed"
    );
}
