//! Reads agent replies aloud with the voice of Live, here or on a phone.
//!
//! Unused means free: nothing exists here until somebody clicks the button of a reply.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use async_channel::Sender;
use creso_agents::LocalSessionId;
use creso_kit::{App, Context, Window};
use creso_live::{Listener, LiveCalls, ReadingEnd, SAMPLE_RATE};
use creso_media::{PcmOutput, Silencer};
use creso_remote::{ReadAloudCaller, ReadAloudEnded, ReadAloudFrame, ReadAloudReason};

use crate::workspace::CresoWorkspace;

/// The reply of a chat that is read in this window. Dropping it makes it silent, so nothing goes
/// on talking after its chat, preview, or window closed.
#[derive(Debug)]
pub(crate) struct Reading {
    pub(crate) msg_id: u64,
    /// Tells this reading from a later one of the same reply.
    number: u64,
    /// `None` once everything was read: the speakers may still play the last moment.
    silencer: Option<Silencer>,
}

impl Reading {
    fn new(msg_id: u64) -> (Self, Silencer) {
        static LAST: AtomicU64 = AtomicU64::new(0);
        let silencer = Silencer::default();
        let reading = Self {
            msg_id,
            number: LAST.fetch_add(1, Ordering::Relaxed),
            silencer: Some(silencer.clone()),
        };
        (reading, silencer)
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        if let Some(silencer) = &self.silencer {
            silencer.silence();
        }
    }
}

/// Takes the reading with this `number` out of `slot` when it ended. Returns whether it was
/// still there: one that the user stopped or replaced has nothing left to report.
fn finish(slot: &mut Option<Reading>, number: u64, end: &ReadingEnd) -> bool {
    let Some(mut reading) = slot.take_if(|reading| reading.number == number) else {
        return false;
    };
    if *end == ReadingEnd::Done {
        reading.silencer = None;
    }
    true
}

/// Plays on this computer.
struct Speakers {
    silencer: Silencer,
    output: Option<PcmOutput>,
    ended: Sender<ReadingEnd>,
}

impl Listener for Speakers {
    fn is_wanted(&self) -> bool {
        !self.silencer.is_silent()
    }

    fn sound(&mut self, pcm: Vec<u8>) -> Result<(), String> {
        let output = match self.output.take() {
            Some(output) => output,
            None => PcmOutput::open(SAMPLE_RATE, self.silencer.clone())
                .map_err(|err| err.to_string())?,
        };
        let plays = output.play(pcm);
        self.output = Some(output);
        if plays || !self.is_wanted() {
            Ok(())
        } else {
            Err(tr!("agents.read_aloud.the_sound_output_is_gone").to_owned())
        }
    }

    fn ended(self: Box<Self>, end: ReadingEnd) {
        if end != ReadingEnd::Done {
            // Something else talks now, so what is left must not play over it.
            self.silencer.silence();
        }
        let _ = self.ended.try_send(end);
    }
}

/// Plays on a phone.
struct Phone(Sender<ReadAloudFrame>);

impl Listener for Phone {
    fn is_wanted(&self) -> bool {
        !self.0.is_closed()
    }

    fn sound(&mut self, pcm: Vec<u8>) -> Result<(), String> {
        // A phone that is gone is noticed by `is_wanted`.
        let _ = self.0.try_send(ReadAloudFrame::Sound(pcm));
        Ok(())
    }

    fn ended(self: Box<Self>, end: ReadingEnd) {
        let end = match (problem(&end), end) {
            (Some(message), _) => ReadAloudEnded::failed(message),
            (None, end) => ReadAloudEnded {
                reason: if end == ReadingEnd::Done {
                    ReadAloudReason::Done
                } else {
                    ReadAloudReason::Stopped
                },
                message: None,
            },
        };
        let _ = self.0.try_send(ReadAloudFrame::Ended(end));
    }
}

/// What the user should know about how reading ended.
fn problem(end: &ReadingEnd) -> Option<String> {
    match end {
        ReadingEnd::Done | ReadingEnd::Stopped => None,
        ReadingEnd::InCall => Some(tr!("agents.read_aloud.the_voice_is_in_a_live_call").to_owned()),
        ReadingEnd::NothingToSay => {
            Some(tr!("agents.read_aloud.only_code_or_tables_to_read").to_owned())
        }
        ReadingEnd::TooSlow => Some(tr!("agents.read_aloud.this_computer_is_too_slow").to_owned()),
        ReadingEnd::Failed(message) => Some(tr!("agents.read_aloud.could_not_read_it", message)),
    }
}

/// What this installation lacks to speak.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Missing {
    Program,
    Model,
}

/// Starts to read `text`. Looks at the disk, so call it on the background executor.
fn start(calls: &LiveCalls, text: &str, listener: Box<dyn Listener>) -> Result<(), Missing> {
    let program = creso_live::voice_program().ok_or(Missing::Program)?;
    let files = creso_speech::installed_voice_model().ok_or(Missing::Model)?;
    calls.read_aloud(text, program, files, listener);
    Ok(())
}

/// Reads a reply on a phone that asked for it.
pub(crate) fn on_phone(caller: ReadAloudCaller, cx: &mut App) {
    let calls: Arc<LiveCalls> = crate::live_call::calls(cx);
    cx.background_executor()
        .spawn(async move {
            let phone = caller.outgoing.clone();
            let Err(missing) = start(&calls, &caller.text, Box::new(Phone(caller.outgoing))) else {
                return;
            };
            let message = match missing {
                Missing::Program => tr!("remote.live_call.this_version_has_no_voice_for"),
                Missing::Model => tr!("remote.live_call.download_the_voice_in_settings"),
            };
            let _ = phone.try_send(ReadAloudFrame::Ended(ReadAloudEnded::failed(message)));
        })
        .detach();
}

/// Whether `message` still says that a reply is read although none of `readings` is left.
fn is_outdated<'a>(message: &str, mut readings: impl Iterator<Item = &'a Option<Reading>>) -> bool {
    message == tr!("agents.read_aloud.reading_the_reply_aloud") && readings.all(Option::is_none)
}

/// Takes back the notice that a reply is read, once none is. Another notice stays.
fn clear_notice(workspace: &mut CresoWorkspace, cx: &App) {
    let chats = &workspace.agent_state(cx).ui_by_chat;
    let outdated = workspace
        .status
        .message()
        .is_some_and(|message| is_outdated(message, chats.values().map(|chat| &chat.reading)));
    if outdated {
        workspace.clear_info_notice();
    }
}

/// Reads a reply aloud, or stops when it is being read.
pub(crate) fn toggle(
    workspace: &mut CresoWorkspace,
    local_id: LocalSessionId,
    msg_id: u64,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some((chat_id, text)) =
        workspace
            .agent_session_or_preview(local_id, cx)
            .and_then(|session| {
                let text = session.message_text(msg_id)?.to_owned();
                Some((session.chat_id.clone(), text))
            })
    else {
        return;
    };
    let (reading, silencer) = Reading::new(msg_id);
    let number = reading.number;
    let starts = workspace.update_agent_state(cx, |agents| {
        let slot = &mut agents.ui_for_chat_mut(&chat_id).reading;
        let was_read = slot.take().is_some_and(|before| before.msg_id == msg_id);
        if !was_read {
            *slot = Some(reading);
        }
        !was_read
    });
    cx.notify();
    if !starts {
        clear_notice(workspace, cx);
        return;
    }
    workspace.set_info(tr!("agents.read_aloud.reading_the_reply_aloud"));
    let calls = crate::live_call::calls(cx);
    cx.spawn_in(window, async move |this, cx| {
        let (ended, end) = async_channel::bounded(1);
        let speakers = Box::new(Speakers {
            silencer,
            output: None,
            ended,
        });
        let started = cx
            .background_executor()
            .spawn(async move { start(&calls, &text, speakers) })
            .await;
        let end = match started {
            // The reading is gone without a word when its thread did not start.
            Ok(()) => end.recv().await.unwrap_or(ReadingEnd::Stopped),
            Err(_) => ReadingEnd::Stopped,
        };
        let _ = this.update_in(cx, |this, window, cx| {
            let was_there = this.update_agent_state(cx, |agents| {
                let ui = agents.ui_by_chat.get_mut(&chat_id);
                ui.is_some_and(|ui| finish(&mut ui.reading, number, &end))
            });
            clear_notice(this, cx);
            cx.notify();
            if !was_there {
                return;
            }
            match started {
                Err(Missing::Program) => {
                    this.set_info(tr!("remote.live_call.this_version_has_no_voice_for"));
                }
                Err(Missing::Model) => {
                    this.open_speech_settings(window, cx);
                    this.set_info(tr!("agents.read_aloud.download_the_voice_to_have"));
                }
                Ok(()) => {
                    if let Some(problem) = problem(&end) {
                        this.set_info(problem);
                    }
                }
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use creso_live::{Listener, ReadingEnd};
    use creso_remote::{ReadAloudFrame, ReadAloudReason};

    use super::{Phone, Reading, finish, is_outdated};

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
}
