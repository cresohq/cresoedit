use std::sync::Arc;

use async_channel::{Receiver, Sender};
use creso_agents::{ChatMessage, ChatMessageRole};
use creso_live::{Listener, ReadingEnd};
use creso_media::Silencer;
use creso_remote::{ReadAloudAt, ReadAloudFrame, ReadAloudReason};

use super::{
    Phone, Playing, ReadHere, Reading, finish, floating_target, has_earlier_notes, is_outdated,
};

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

fn msg(
    id: u64,
    role: ChatMessageRole,
    text: &str,
    streaming: bool,
    answer_start: Option<usize>,
) -> Arc<ChatMessage> {
    Arc::new(ChatMessage {
        id,
        role,
        text: text.to_owned(),
        thinking: String::new(),
        tool_calls: Vec::new(),
        plan: None,
        context_chips: Vec::new(),
        checkpoint: None,
        is_streaming: streaming,
        created_at_secs: None,
        provider: None,
        answer_start,
    })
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
    let (reading, silencer, _, _) = Reading::start_active(1, true, false, 0);
    assert!(!silencer.is_silent());
    drop(reading);
    assert!(silencer.is_silent());
}

#[test]
fn pausing_silences_and_remembers_the_current_sentence() {
    let (mut reading, silencer, progress, _) = Reading::start_active(1, true, true, 0);
    {
        let mut p = progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        p.mark(0, &[50, 50]);
        p.sound(100_000);
        p.mark(2, &[50, 50]);
        p.sound(100_000);
        p.finish_stream();
    }
    assert!(reading.is_playing());
    assert!(reading.pause());
    assert!(!reading.is_playing());
    assert!(silencer.is_silent());
    assert_eq!(reading.sentence, 0);
    assert!(!reading.pause());
}

#[test]
fn the_last_moment_still_plays_when_everything_was_read() {
    let (reading, silencer, _, number) = Reading::start_active(1, true, false, 0);
    let mut slot = Some(reading);
    assert!(finish(&mut slot, number, &ReadingEnd::Done));
    assert!(slot.is_none());
    assert!(!silencer.is_silent());
}

#[test]
fn stopping_pauses_instead_of_discarding_position() {
    let (reading, silencer, _, number) = Reading::start_active(1, true, false, 3);
    let mut slot = Some(reading);
    assert!(finish(&mut slot, number, &ReadingEnd::Stopped));
    let paused = slot.as_ref();
    assert!(paused.is_some_and(|r| !r.is_playing() && r.sentence == 3));
    assert!(silencer.is_silent());
}

#[test]
fn the_end_of_an_earlier_reading_leaves_the_new_one_alone() {
    let (_earlier, _, _, earlier_num) = Reading::start_active(1, true, false, 0);
    let (newer, silencer, _, _) = Reading::start_active(1, true, false, 0);
    let mut slot = Some(newer);
    assert!(!finish(&mut slot, earlier_num, &ReadingEnd::Stopped));
    assert!(slot.as_ref().is_some_and(Reading::is_playing));
    assert!(!silencer.is_silent());
}

#[test]
fn the_notice_goes_with_the_last_active_reading() {
    let ours = tr!("agents.read_aloud.reading_the_reply_aloud");
    let summary = tr!("agents.read_aloud.reading_summary");
    let (reading, _, _, _) = Reading::start_active(1, true, true, 0);
    assert!(is_outdated(ours, [None, None].iter()));
    let active = [None, Some(reading)];
    assert!(!is_outdated(ours, active.iter()));
    assert!(!is_outdated(summary, active.iter()));
    let (mut paused, _, _, _) = Reading::start_active(1, true, true, 0);
    paused.pause();
    assert!(is_outdated(ours, [Some(paused)].iter()));
    assert!(!is_outdated("Saved", [None].iter()));
}

#[test]
fn a_phone_hears_position_marks_and_how_it_ended() -> Result<(), Box<dyn std::error::Error>> {
    let (sender, frames) = async_channel::unbounded();
    let mut phone = Box::new(Phone(sender));
    phone.at(3, &[40, 20], 75);
    assert_eq!(
        frames.try_recv()?,
        ReadAloudFrame::At(ReadAloudAt {
            at: 3,
            weights: vec![40, 20],
            tempo: Some(75),
        })
    );
    phone.ended(ReadingEnd::Done);
    let ReadAloudFrame::Ended(ended) = frames.try_recv()? else {
        return Err("expected the end".into());
    };
    assert_eq!(ended.reason, ReadAloudReason::Done);

    for (end, reason) in [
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

#[test]
fn floating_target_picks_latest_at_bottom_and_visible_when_scrolled_up() {
    let messages = vec![
        msg(1, ChatMessageRole::User, "hi", false, None),
        msg(2, ChatMessageRole::Assistant, "first reply", false, None),
        msg(3, ChatMessageRole::User, "next", false, None),
        msg(
            4,
            ChatMessageRole::Assistant,
            "notes.\n\nfinal.",
            false,
            Some(8),
        ),
        msg(5, ChatMessageRole::Assistant, "streaming...", true, None),
    ];
    // At end: latest finished reply (id 4, skipping streaming id 5).
    assert_eq!(
        floating_target(&messages, true, 3..5).map(|m| m.id),
        Some(4)
    );
    // Scrolled up viewing message index 1 (id 2): picks id 2.
    assert_eq!(
        floating_target(&messages, false, 0..2).map(|m| m.id),
        Some(2)
    );
    // Scrolled up viewing only user message index 2 (id 3): falls back to previous reply (id 2).
    assert_eq!(
        floating_target(&messages, false, 2..3).map(|m| m.id),
        Some(2)
    );
    // Empty or only user messages: none.
    assert_eq!(
        floating_target(messages.get(..1).unwrap_or_default(), true, 0..1),
        None
    );
}

#[test]
fn earlier_notes_detects_non_empty_prefix_before_answer() {
    let plain = msg(
        1,
        ChatMessageRole::Assistant,
        "Only answer.",
        false,
        Some(0),
    );
    let with_notes = msg(
        2,
        ChatMessageRole::Assistant,
        "Checking...\n\nDone.",
        false,
        Some(13),
    );
    let blank_prefix = msg(3, ChatMessageRole::Assistant, "   Done.", false, Some(3));
    let unknown = msg(4, ChatMessageRole::Assistant, "Old message.", false, None);
    assert!(!has_earlier_notes(&plain));
    assert!(has_earlier_notes(&with_notes));
    assert!(!has_earlier_notes(&blank_prefix));
    assert!(!has_earlier_notes(&unknown));
}
