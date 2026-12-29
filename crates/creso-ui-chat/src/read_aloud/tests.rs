use async_channel::{Receiver, Sender};
use creso_live::{Listener, ReadingEnd};
use creso_media::Silencer;
use creso_remote::{ReadAloudFrame, ReadAloudReason};

use super::{Phone, Playing, ReadHere, Reading, finish, is_outdated};

/// Adds sound that plays as long as the returned silencer and sender exist.
fn play(here: &mut ReadHere) -> (Silencer, Sender<ReadingEnd>, Receiver<ReadingEnd>) {
    let silencer = Silencer::default();
    let (ended, end) = async_channel::bounded(1);
    here.add(Playing {
        silencer: silencer.clone(),
        ended: ended.downgrade(),
    });
    (silencer, ended, end)
}

#[test]
fn a_dictation_ends_all_sound_here() {
    let mut here = ReadHere::default();
    // Was read to its end, so its window waits no longer, but its last moment still plays.
    let (last_moment, _, _) = play(&mut here);
    let (current, _ended, end) = play(&mut here);
    here.make_way(|| true);
    assert!(last_moment.is_silent());
    assert!(current.is_silent());
    assert_eq!(end.try_recv(), Ok(ReadingEnd::Stopped));
    assert!(here.0.is_empty());
}

#[test]
fn reading_goes_on_when_no_dictation_started() {
    let mut here = ReadHere::default();
    let (current, _ended, end) = play(&mut here);
    here.make_way(|| false);
    assert!(!current.is_silent());
    assert!(end.is_empty());
    here.make_way(|| true);
    assert!(current.is_silent(), "a later dictation still ends it");
}

#[test]
fn sound_that_is_over_is_forgotten() {
    let mut here = ReadHere::default();
    drop(play(&mut here));
    let stopped = play(&mut here);
    stopped.0.silence();
    let _current = play(&mut here);
    assert_eq!(here.0.len(), 1);
}

#[test]
fn a_window_notices_a_reading_that_is_gone_without_a_word() {
    let mut here = ReadHere::default();
    let (_silencer, ended, end) = play(&mut here);
    drop(ended);
    assert!(end.is_closed());
}

#[test]
fn a_reading_is_silent_once_it_is_gone() {
    let (reading, silencer) = Reading::new(1);
    assert!(!silencer.is_silent());
    drop(reading);
    assert!(silencer.is_silent());
}

#[test]
fn the_last_moment_still_plays_when_everything_was_read() {
    let (reading, silencer) = Reading::new(1);
    let number = reading.number;
    let mut slot = Some(reading);
    assert!(finish(&mut slot, number, &ReadingEnd::Done));
    assert!(slot.is_none());
    assert!(!silencer.is_silent());
}

#[test]
fn the_end_of_an_earlier_reading_leaves_the_new_one_alone() {
    let (earlier, _) = Reading::new(1);
    let (newer, silencer) = Reading::new(1);
    let mut slot = Some(newer);
    assert!(!finish(&mut slot, earlier.number, &ReadingEnd::Stopped));
    assert!(slot.is_some());
    assert!(!silencer.is_silent());
}

#[test]
fn the_notice_goes_with_the_last_reading() {
    let ours = tr!("agents.read_aloud.reading_the_reply_aloud");
    let (reading, _) = Reading::new(1);
    assert!(is_outdated(ours, [None, None].iter()));
    assert!(!is_outdated(ours, [None, Some(reading)].iter()));
    assert!(!is_outdated("Saved", [None].iter()));
}

#[test]
fn a_phone_hears_how_it_ended() -> Result<(), Box<dyn std::error::Error>> {
    for (end, reason) in [
        (ReadingEnd::Done, ReadAloudReason::Done),
        (ReadingEnd::Stopped, ReadAloudReason::Stopped),
        (ReadingEnd::TooSlow, ReadAloudReason::Failed),
        (ReadingEnd::NothingToSay, ReadAloudReason::Failed),
    ] {
        let (sender, frames) = async_channel::unbounded();
        Box::new(Phone(sender)).ended(end);
        let ReadAloudFrame::Ended(ended) = frames.try_recv()? else {
            return Err("expected the end".into());
        };
        assert_eq!(ended.reason, reason);
        assert_eq!(ended.message.is_some(), reason == ReadAloudReason::Failed);
    }
    Ok(())
}
