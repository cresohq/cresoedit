//! Reads agent replies aloud with the voice of Live, here or on a phone.
//!
//! Unused means free: nothing exists here until somebody clicks the button of a reply.

use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use async_channel::{Sender, WeakSender};
use creso_agents::{ChatMessage, ChatMessageRole};
use creso_chats_client::copy::ChatKey;
use creso_kit::{App, BorrowAppContext as _, Global, Window};
use creso_live::{Listener, LiveCalls, PlaybackProgress, ReadingEnd, SAMPLE_RATE};
use creso_media::{PcmOutput, Silencer};
use creso_remote::{ReadAloudAt, ReadAloudCaller, ReadAloudEnded, ReadAloudFrame, ReadAloudReason};

use crate::{Chat, ChatContext};

/// Active playback handle. Dropping it silences the audio output immediately.
#[derive(Debug)]
struct ActiveReading {
    /// Tells this reading from a later one of the same reply.
    number: u64,
    /// `None` once everything was read: the speakers may still play the last moment.
    silencer: Option<Silencer>,
    progress: Arc<Mutex<PlaybackProgress>>,
}

impl Drop for ActiveReading {
    fn drop(&mut self) {
        if let Some(silencer) = &self.silencer {
            silencer.silence();
        }
    }
}

/// The reply of a chat that is read or paused in this window. Dropping an active reading makes it
/// silent, so nothing goes on talking after its chat, preview, or window closed.
#[derive(Debug)]
pub(crate) struct Reading {
    pub(crate) msg_id: u64,
    /// Whether only the final answer after the last tool is read.
    pub(crate) only_answer: bool,
    /// Whether this reply has intermediate text before its final answer.
    pub(crate) has_earlier_notes: bool,
    /// 0-based sentence index to resume from when paused.
    pub(crate) sentence: usize,
    active: Option<ActiveReading>,
}

impl Reading {
    pub(crate) fn start_active(
        msg_id: u64,
        only_answer: bool,
        has_earlier_notes: bool,
        sentence: usize,
    ) -> (Self, Silencer, Arc<Mutex<PlaybackProgress>>, u64) {
        static LAST: AtomicU64 = AtomicU64::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        let silencer = Silencer::default();
        let progress = Arc::new(Mutex::new(PlaybackProgress::default()));
        let reading = Self {
            msg_id,
            only_answer,
            has_earlier_notes,
            sentence,
            active: Some(ActiveReading {
                number,
                silencer: Some(silencer.clone()),
                progress: Arc::clone(&progress),
            }),
        };
        (reading, silencer, progress, number)
    }

    pub(crate) const fn is_playing(&self) -> bool {
        self.active.is_some()
    }

    /// Stops playback and remembers the sentence currently heard.
    pub(crate) fn pause(&mut self) -> bool {
        let Some(active) = self.active.take() else {
            return false;
        };
        let played = active.silencer.as_ref().map_or(0, Silencer::played_bytes);
        let at = active
            .progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sentence_at(played);
        if let Some(sentence) = at {
            self.sentence = sentence;
        }
        drop(active);
        true
    }
}

/// Applies the end of active reading `number` to `slot`. Returns whether `number` was still active.
fn finish(slot: &mut Option<Reading>, number: u64, end: &ReadingEnd) -> bool {
    let matches = slot
        .as_ref()
        .and_then(|reading| reading.active.as_ref())
        .is_some_and(|active| active.number == number);
    if !matches {
        return false;
    }
    match end {
        ReadingEnd::Done => {
            if let Some(mut reading) = slot.take()
                && let Some(active) = &mut reading.active
            {
                active.silencer = None;
            }
        }
        ReadingEnd::Stopped => {
            if let Some(reading) = slot.as_mut() {
                reading.pause();
            }
        }
        ReadingEnd::InCall
        | ReadingEnd::NothingToSay
        | ReadingEnd::TooSlow
        | ReadingEnd::Failed(_) => {
            *slot = None;
        }
    }
    true
}

/// Whether `message` is a finished assistant reply with readable text.
pub(crate) fn is_finished_reply(message: &ChatMessage) -> bool {
    message.role == ChatMessageRole::Assistant
        && !message.is_streaming
        && !message.text.trim().is_empty()
}

/// Whether `messages` contains at least one finished assistant reply.
pub(crate) fn has_finished_reply(messages: &[Arc<ChatMessage>]) -> bool {
    messages.iter().any(|message| is_finished_reply(message))
}

/// Whether `message` has non-empty intermediate notes before its final answer.
pub(crate) fn has_earlier_notes(message: &ChatMessage) -> bool {
    message.answer_start.is_some_and(|start| {
        start > 0
            && message
                .text
                .get(..start)
                .is_some_and(|before| !before.trim().is_empty())
    })
}

/// Picks which finished assistant reply the floating read-aloud button should read:
/// at the end of the chat, the latest finished reply; when scrolled up, the finished reply
/// currently visible in the viewport, falling back to the last one before it or the latest overall.
pub(crate) fn floating_target(
    messages: &[Arc<ChatMessage>],
    at_end: bool,
    visible: Range<usize>,
) -> Option<&ChatMessage> {
    if at_end {
        return messages
            .iter()
            .rev()
            .find(|message| is_finished_reply(message))
            .map(Arc::as_ref);
    }
    let start = visible.start.min(messages.len());
    let end = visible.end.min(messages.len());
    if start < end
        && let Some(found) = messages.get(start..end).and_then(|slice| {
            slice
                .iter()
                .rev()
                .find(|message| is_finished_reply(message))
        })
    {
        return Some(found.as_ref());
    }
    messages
        .get(..start)
        .and_then(|before| {
            before
                .iter()
                .rev()
                .find(|message| is_finished_reply(message))
        })
        .or_else(|| {
            messages
                .iter()
                .rev()
                .find(|message| is_finished_reply(message))
        })
        .map(Arc::as_ref)
}

/// Sound of a reply that may play on this computer.
#[derive(Debug)]
struct Playing {
    silencer: Silencer,
    /// Tells the window of the reply how the reading ended. Weak, because the window also has to
    /// notice when the reading is gone without a word.
    ended: WeakSender<ReadingEnd>,
}

/// Everything that is read on this computer, in whatever window: the current reply, and earlier
/// ones whose last moment still plays.
#[derive(Debug, Default)]
struct ReadHere(Vec<Playing>);

impl Global for ReadHere {}

impl ReadHere {
    fn add(&mut self, playing: Playing) {
        self.forget_finished();
        self.0.push(playing);
    }

    fn forget_finished(&mut self) {
        self.0
            .retain(|playing| !playing.silencer.is_silent() && !playing.silencer.is_unused());
    }

    /// Runs `start` in silence. When it returns that something started, all reading ends;
    /// otherwise it goes on.
    fn make_way(&mut self, start: impl FnOnce() -> bool) {
        for playing in &self.0 {
            playing.silencer.hold(true);
        }
        if start() {
            for playing in self.0.drain(..) {
                playing.silencer.silence();
                if let Some(ended) = playing.ended.upgrade() {
                    // Fails when the reading has ended by itself, which its window knows then.
                    let _ = ended.try_send(ReadingEnd::Stopped);
                }
            }
        } else {
            for playing in &self.0 {
                playing.silencer.hold(false);
            }
        }
    }
}

/// Runs `start`, which starts a dictation and returns whether it did. The microphone does not
/// hear a reply that is read on this computer: it is silent meanwhile, and ends when the
/// dictation started. A phone reads on.
pub(crate) fn make_way_for_dictation(cx: &mut App, start: impl FnOnce(&mut App) -> bool) {
    if cx
        .try_global::<ReadHere>()
        .is_none_or(|here| here.0.is_empty())
    {
        start(cx);
        return;
    }
    cx.update_global(|here: &mut ReadHere, cx| here.make_way(|| start(cx)));
}

/// Plays on this computer.
struct Speakers {
    silencer: Silencer,
    progress: Arc<Mutex<PlaybackProgress>>,
    output: Option<PcmOutput>,
    ended: Sender<ReadingEnd>,
}

impl Listener for Speakers {
    fn is_wanted(&self) -> bool {
        !self.silencer.is_silent()
    }

    fn at(&mut self, sentence: usize, weights: &[usize], _tempo: u16) {
        self.progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .mark(sentence, weights);
    }

    fn sound(&mut self, pcm: Vec<u8>) -> Result<(), String> {
        let len = pcm.len();
        let output = match self.output.take() {
            Some(output) => output,
            None => PcmOutput::open(SAMPLE_RATE, self.silencer.clone())
                .map_err(|err| err.to_string())?,
        };
        self.progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sound(len);
        let plays = output.play(pcm);
        self.output = Some(output);
        if plays || !self.is_wanted() {
            Ok(())
        } else {
            Err(tr!("agents.read_aloud.the_sound_output_is_gone").to_owned())
        }
    }

    fn ended(self: Box<Self>, end: ReadingEnd) {
        if end == ReadingEnd::Done {
            self.progress
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .finish_stream();
        } else {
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

    fn at(&mut self, sentence: usize, weights: &[usize], tempo: u16) {
        let _ = self.0.try_send(ReadAloudFrame::At(ReadAloudAt {
            at: sentence,
            weights: weights.to_vec(),
            tempo: Some(tempo),
        }));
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

/// Starts to read `text` from sentence `from`. Looks at the disk, so call it on the background
/// executor.
fn start_from(
    calls: &LiveCalls,
    text: &str,
    from: usize,
    listener: Box<dyn Listener>,
) -> Result<(), Missing> {
    let program = creso_live::voice_program().ok_or(Missing::Program)?;
    let files = creso_speech::installed_voice_model().ok_or(Missing::Model)?;
    calls.read_aloud_from(text, from, program, files, listener);
    Ok(())
}

/// Reads a reply on a phone that asked for it.
pub fn on_phone(caller: ReadAloudCaller, cx: &mut App) {
    let calls: Arc<LiveCalls> = crate::live_voice::calls(cx);
    cx.background_executor()
        .spawn(async move {
            let phone = caller.outgoing.clone();
            let Err(missing) = start_from(
                &calls,
                &caller.text,
                caller.from,
                Box::new(Phone(caller.outgoing)),
            ) else {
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

/// Whether `message` still says that a reply is read although none of `readings` is actively playing.
fn is_outdated<'a>(message: &str, mut readings: impl Iterator<Item = &'a Option<Reading>>) -> bool {
    let is_reading_notice = message == tr!("agents.read_aloud.reading_the_reply_aloud")
        || message == tr!("agents.read_aloud.reading_summary");
    is_reading_notice && readings.all(|reading| reading.as_ref().is_none_or(|r| !r.is_playing()))
}

/// Takes back the notice that a reply is read, once none is playing. Another notice stays.
fn clear_notice(workspace: &mut Chat, cx: &App) {
    let chats = &workspace.agent_state(cx).ui_by_chat;
    let outdated = workspace
        .notice()
        .is_some_and(|message| is_outdated(message, chats.values().map(|chat| &chat.reading)));
    if outdated {
        workspace.clear_info();
    }
}

/// Toggles reading `msg_id`: pauses if it is playing, resumes if it is paused, or starts reading
/// its final answer from the beginning.
pub(crate) fn toggle(
    workspace: &mut Chat,
    chat_key: ChatKey,
    msg_id: u64,
    window: &Window,
    cx: &mut ChatContext<'_>,
) {
    let Some(chat_id) = workspace
        .agent_session_or_preview(chat_key, cx)
        .map(|session| session.chat_id.clone())
    else {
        return;
    };
    let current = workspace
        .agent_state(cx)
        .ui_by_chat
        .get(&chat_id)
        .and_then(|ui| ui.reading.as_ref())
        .filter(|reading| reading.msg_id == msg_id)
        .map(|reading| (reading.is_playing(), reading.only_answer, reading.sentence));
    match current {
        Some((true, _, _)) => pause(workspace, chat_key, cx),
        Some((false, only_answer, sentence)) => {
            begin(
                workspace,
                chat_key,
                msg_id,
                only_answer,
                sentence,
                window,
                cx,
            );
        }
        None => begin(workspace, chat_key, msg_id, true, 0, window, cx),
    }
}

/// Starts reading the smart floating target (latest finished reply, or the visible one when
/// scrolled up).
pub(crate) fn read_floating(
    workspace: &mut Chat,
    chat_key: ChatKey,
    window: &Window,
    cx: &mut ChatContext<'_>,
) {
    let target = workspace
        .agent_session_or_preview(chat_key, cx)
        .and_then(|session| {
            let (at_end, visible) = workspace
                .agent_state(cx)
                .ui_by_chat
                .get(&session.chat_id)
                .map_or((true, 0..0), |ui| {
                    (ui.timeline.is_following_tail(), ui.timeline.visible_range())
                });
            floating_target(&session.messages, at_end, visible).map(|message| message.id)
        });
    if let Some(msg_id) = target {
        begin(workspace, chat_key, msg_id, true, 0, window, cx);
    }
}

/// Pauses the active reading in `chat_key`, keeping its position so it can be resumed.
pub(crate) fn pause(workspace: &mut Chat, chat_key: ChatKey, cx: &mut ChatContext<'_>) {
    let Some(chat_id) = workspace
        .agent_session_or_preview(chat_key, cx)
        .map(|session| session.chat_id.clone())
    else {
        return;
    };
    let paused = workspace.update_agent_state(cx, |agents| {
        agents
            .ui_by_chat
            .get_mut(&chat_id)
            .and_then(|ui| ui.reading.as_mut())
            .is_some_and(Reading::pause)
    });
    if paused {
        clear_notice(workspace, cx);
        cx.notify();
    }
}

/// Resumes a paused reading in `chat_key` from its saved sentence.
pub(crate) fn resume(
    workspace: &mut Chat,
    chat_key: ChatKey,
    window: &Window,
    cx: &mut ChatContext<'_>,
) {
    let Some(chat_id) = workspace
        .agent_session_or_preview(chat_key, cx)
        .map(|session| session.chat_id.clone())
    else {
        return;
    };
    let paused = workspace
        .agent_state(cx)
        .ui_by_chat
        .get(&chat_id)
        .and_then(|ui| ui.reading.as_ref())
        .filter(|reading| !reading.is_playing())
        .map(|reading| (reading.msg_id, reading.only_answer, reading.sentence));
    if let Some((msg_id, only_answer, sentence)) = paused {
        begin(
            workspace,
            chat_key,
            msg_id,
            only_answer,
            sentence,
            window,
            cx,
        );
    }
}

/// Stops reading in `chat_key` completely and clears the saved position.
pub(crate) fn stop(workspace: &mut Chat, chat_key: ChatKey, cx: &mut ChatContext<'_>) {
    let Some(chat_id) = workspace
        .agent_session_or_preview(chat_key, cx)
        .map(|session| session.chat_id.clone())
    else {
        return;
    };
    let had = workspace.update_agent_state(cx, |agents| {
        agents
            .ui_by_chat
            .get_mut(&chat_id)
            .and_then(|ui| ui.reading.take())
            .is_some()
    });
    if had {
        clear_notice(workspace, cx);
        cx.notify();
    }
}

/// Switches the active or paused reading in `chat_key` between summary-only and full reply.
pub(crate) fn set_only_answer(
    workspace: &mut Chat,
    chat_key: ChatKey,
    only_answer: bool,
    window: &Window,
    cx: &mut ChatContext<'_>,
) {
    let Some(chat_id) = workspace
        .agent_session_or_preview(chat_key, cx)
        .map(|session| session.chat_id.clone())
    else {
        return;
    };
    let msg_id = workspace
        .agent_state(cx)
        .ui_by_chat
        .get(&chat_id)
        .and_then(|ui| ui.reading.as_ref())
        .map(|reading| reading.msg_id);
    if let Some(msg_id) = msg_id {
        begin(workspace, chat_key, msg_id, only_answer, 0, window, cx);
    }
}

fn begin(
    workspace: &mut Chat,
    chat_key: ChatKey,
    msg_id: u64,
    only_answer: bool,
    from: usize,
    window: &Window,
    cx: &mut ChatContext<'_>,
) {
    let Some((chat_id, text, earlier_notes)) = workspace
        .agent_session_or_preview(chat_key, cx)
        .and_then(|session| {
            let message = session.messages.iter().find(|msg| msg.id == msg_id)?;
            let earlier = has_earlier_notes(message);
            let text = if only_answer {
                message.answer()
            } else {
                message.text.as_str()
            };
            Some((session.chat_id.clone(), text.to_owned(), earlier))
        })
    else {
        return;
    };
    let (reading, silencer, progress, number) =
        Reading::start_active(msg_id, only_answer, earlier_notes, from);
    workspace.update_agent_state(cx, |agents| {
        agents.ui_for_chat_mut(&chat_id).reading = Some(reading);
    });
    cx.notify();
    workspace.set_info(if only_answer && earlier_notes {
        tr!("agents.read_aloud.reading_summary")
    } else {
        tr!("agents.read_aloud.reading_the_reply_aloud")
    });
    let calls = crate::live_voice::calls(cx);
    let (ended, end) = async_channel::bounded(1);
    cx.default_global::<ReadHere>().add(Playing {
        silencer: silencer.clone(),
        ended: ended.downgrade(),
    });
    cx.spawn_in(window, async move |this, cx| {
        let speakers = Box::new(Speakers {
            silencer,
            progress,
            output: None,
            ended,
        });
        let started = cx
            .background_executor()
            .spawn(async move { start_from(&calls, &text, from, speakers) })
            .await;
        let end = match started {
            // The reading is gone without a word when its thread did not start.
            Ok(()) => end.recv().await.unwrap_or(ReadingEnd::Stopped),
            Err(_) => ReadingEnd::Stopped,
        };
        let _ = this.update_in(cx, |this, window, cx| {
            let was_there = this.update_agent_state(cx, |agents| {
                let ui = agents.ui_by_chat.get_mut(&chat_id);
                ui.is_some_and(|ui| {
                    if started.is_err() {
                        ui.reading = None;
                        true
                    } else {
                        finish(&mut ui.reading, number, &end)
                    }
                })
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
                    this.open_voice_settings(window, cx);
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
mod tests;
