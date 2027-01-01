use std::time::{Duration, Instant};

use proptest::prelude::*;

use super::Pace;
use crate::voice::pauses::{Next, Pauses, leading_silence};
use crate::voice::tempo::Tempo;

/// 100 ms of speech.
fn sound() -> Vec<u8> {
    3000_i16.to_le_bytes().repeat(2400)
}

/// Plays 20 pieces of 100 ms, each made in `work` ms, and returns the milliseconds at which
/// each arrives at the phone.
fn arrivals(speed: Option<f64>, work: impl Fn(u64) -> u64) -> Vec<(u64, usize)> {
    let start = Instant::now();
    let mut pace = Pace::default();
    let mut sentence = pace.sentence(speed, Tempo::NORMAL);
    let mut at = 0;
    let mut played = Vec::new();
    for piece in 0..20 {
        at += work(piece);
        let sound = sentence.push(sound(), start + Duration::from_millis(at));
        if !sound.is_empty() {
            played.push((at, sound.len() / 4800));
        }
    }
    let rest = sentence.finish(start + Duration::from_millis(at));
    if !rest.is_empty() {
        played.push((at, rest.len() / 4800));
    }
    played
}

/// How often a phone that plays `arrivals` falls silent between them.
fn gaps(arrivals: &[(u64, usize)]) -> usize {
    let mut until = None;
    let mut gaps = 0;
    for (at, pieces) in arrivals {
        let start = until.map_or(*at, |until: u64| until.max(*at));
        gaps += usize::from(until.is_some_and(|until| *at > until));
        until = Some(start + *pieces as u64 * 100);
    }
    gaps
}

#[test]
fn a_fast_voice_is_heard_at_once() {
    let played = arrivals(Some(18.0), |_| 10);
    assert_eq!(played.first(), Some(&(10, 1)));
    assert_eq!(played.len(), 20);
}

/// Measured on a Mac: when each piece arrives, and how much sound there is then, in milliseconds.
#[test]
fn an_unmeasured_voice_does_not_stop_after_its_first_syllable() {
    let new = [
        (810, 80),
        (990, 240),
        (1220, 560),
        (1540, 1200),
        (1730, 1840),
        (1940, 2480),
    ];
    let busy = [
        (60, 80),
        (120, 240),
        (370, 560),
        (620, 1200),
        (860, 1840),
        (1090, 2480),
    ];
    for (name, pieces, starts) in [("new", new, 1540), ("busy", busy, 620)] {
        let start = Instant::now();
        let mut pace = Pace::default();
        let mut sentence = pace.sentence(None, Tempo::NORMAL);
        let mut before = 0;
        let mut played = Vec::new();
        for (at, total) in pieces {
            let sound = 3000_i16.to_le_bytes().repeat((total - before) * 24);
            before = total;
            let sound = sentence.push(sound, start + Duration::from_millis(at));
            if !sound.is_empty() {
                played.push((at, sound.len() / 48));
            }
        }
        assert_eq!(
            played,
            [(starts, 1200), (pieces[4].0, 640), (pieces[5].0, 640)],
            "{name}"
        );
    }
}

#[test]
fn a_sentence_starts_with_enough_until_the_next_piece() {
    let start = Instant::now();
    let mut pace = Pace::default();
    let mut sentence = pace.sentence(Some(2.7), Tempo::NORMAL);
    assert_eq!(sentence.push(sound(), start).len(), 0);
    assert_eq!(sentence.push(sound(), start).len(), 0);
    assert_eq!(sentence.push(sound(), start).len(), 4800 * 3);
    assert_eq!(sentence.push(sound(), start).len(), 4800);
    // What the phone still plays counts, so the next sentence follows at once.
    let mut next = pace.sentence(Some(2.7), Tempo::NORMAL);
    assert_eq!(next.push(sound(), start).len(), 4800);
    // The end of a short one is never lost.
    pace.silence();
    let mut short = pace.sentence(Some(2.7), Tempo::NORMAL);
    assert_eq!(short.push(sound(), start).len(), 0);
    assert_eq!(short.finish(start).len(), 4800);
}

#[test]
fn a_slow_voice_speaks_whole_sentences() {
    assert_eq!(arrivals(Some(1.1), |_| 90), [(1800, 20)]);
}

#[test]
fn a_voice_that_gets_slow_pauses_once() {
    let played = arrivals(Some(3.0), |piece| if piece < 5 { 30 } else { 300 });
    assert_eq!(gaps(&played), 1);
    assert_eq!(played.iter().map(|(_, pieces)| pieces).sum::<usize>(), 20);
}

#[test]
fn a_pause_of_the_speaker_is_not_a_gap() {
    let start = Instant::now();
    let mut pace = Pace::default();
    let mut sentence = pace.sentence(Some(18.0), Tempo::NORMAL);
    assert_eq!(sentence.push(sound(), start).len(), 4800);
    let mut after_pause = vec![0; 4800 * 4];
    after_pause.extend(sound());
    let late = start + Duration::from_millis(400);
    // The user already heard 300 of the 400 ms of silence.
    assert_eq!(sentence.push(after_pause, late).len(), 4800 * 2);
    let later = start + Duration::from_millis(1500);
    assert_eq!(sentence.push(sound(), later).len(), 0);
    assert_eq!(sentence.finish(later).len(), 4800);
}

#[test]
fn a_dropped_sentence_does_not_count_for_the_next() {
    let start = Instant::now();
    let mut pace = Pace::default();
    let _ = pace
        .sentence(Some(18.0), Tempo::NORMAL)
        .push(sound(), start);
    pace.silence();
    let mut next = pace.sentence(Some(18.0), Tempo::NORMAL);
    let later = start + Duration::from_secs(9);
    assert_eq!(next.push(sound(), later).len(), 4800);
}

#[test]
fn a_long_passage_goes_on_after_a_pause_when_the_voice_gets_slow() {
    let start = Instant::now();
    let mut pace = Pace::default();
    let mut passage = pace.sentence(Some(3.0), Tempo::NORMAL);
    let second = sound().repeat(10);
    assert_eq!(passage.push(second.clone(), start).len(), second.len());
    let late = start + Duration::from_secs(5);
    let mut held = 0;
    while passage.push(second.clone(), late).is_empty() {
        held += 1;
    }
    assert_eq!(held, 7, "eight seconds are enough");
    assert_eq!(passage.push(second.clone(), late).len(), second.len());
}

proptest! {
    #[test]
    fn nothing_is_lost_and_at_most_one_pause_is_heard(
        work in proptest::collection::vec(1_u64..400, 20),
        speed in proptest::option::of(0.5_f64..20.0),
    ) {
        let played = arrivals(speed, |piece| {
            usize::try_from(piece).ok().and_then(|at| work.get(at)).copied().unwrap_or(1)
        });
        prop_assert_eq!(played.iter().map(|(_, pieces)| pieces).sum::<usize>(), 20);
        prop_assert!(gaps(&played) <= 1);
    }
}

/// Speech of the model, `true` for 10 ms that can be heard.
fn speech(parts: &[(bool, usize)]) -> Vec<bool> {
    let runs = parts.iter().map(|(loud, frames)| vec![*loud; *frames]);
    runs.flatten().collect()
}

/// The longest silence between two sounds that the phone's user hears, in milliseconds, when the
/// voice hands over `speech` in pieces of 640 ms, made at `speed`.
fn longest_silence(speech: &[bool], speed: f64) -> u128 {
    let start = Instant::now();
    let mut pace = Pace::default();
    let mut sentence = pace.sentence(Some(speed), Tempo::NORMAL);
    let mut pauses = Pauses::new(Tempo::NORMAL, 1);
    let mut now = start;
    let mut played = Vec::new();
    for piece in speech.chunks(64) {
        now += Duration::from_millis(piece.len() as u64 * 10).div_f64(speed);
        let sample = |loud: &bool| if *loud { 3000_i16 } else { 0 };
        let sound = piece
            .iter()
            .flat_map(|loud| sample(loud).to_le_bytes().repeat(240));
        if let Next::Play(sound) = pauses.push(&sound.collect::<Vec<u8>>()) {
            played.push((now, sentence.push(sound, now)));
        }
    }
    played.push((now, sentence.finish(now)));
    let (mut until, mut last_heard, mut longest) = (start, None, Duration::ZERO);
    for (at, sound) in played.iter().filter(|(_, sound)| !sound.is_empty()) {
        until = until.max(*at);
        for frame in sound.chunks(480) {
            if leading_silence(frame) == 0 {
                longest = longest.max(last_heard.map_or(Duration::ZERO, |last| until - last));
                last_heard = Some(until + Duration::from_millis(10));
            }
            until += Duration::from_millis(10);
        }
    }
    longest.as_millis()
}

#[test]
fn a_pause_of_the_speaker_does_not_grow_on_a_slower_voice() {
    // "Moment, ich schaue nach.": a word, a long pause, and the rest.
    let moment = speech(&[(false, 20), (true, 40), (false, 90), (true, 200)]);
    // A fast voice plays the shortened pause.
    assert_eq!(longest_silence(&moment, 18.0), 450);
    for speed in [1.6, 1.9, 2.4, 3.0] {
        let silence = longest_silence(&moment, speed);
        assert!((430..=460).contains(&silence), "{silence} ms at {speed}");
    }
    // The same for the longest pause a sentence can have, after a short word.
    let longest = speech(&[(false, 20), (true, 15), (false, 125), (true, 600)]);
    for speed in [1.6, 1.9, 2.4, 3.0] {
        let silence = longest_silence(&longest, speed);
        assert!((430..=460).contains(&silence), "{silence} ms at {speed}");
    }
    // Short pauses stay short.
    let short = speech(&[(false, 20), (true, 60), (false, 20), (true, 300)]);
    for speed in [1.9, 2.4, 3.0, 18.0] {
        let silence = longest_silence(&short, speed);
        assert!((190..=210).contains(&silence), "{silence} ms at {speed}");
    }
}

#[test]
fn a_fast_tempo_needs_a_faster_voice() {
    let mut pace = Pace::default();
    let mut waits = |percent| {
        let sentence = pace.sentence(Some(2.0), Tempo::new(percent));
        sentence.waits_for_end
    };
    assert!(!waits(100));
    assert!(!waits(125));
    assert!(waits(150));
}
