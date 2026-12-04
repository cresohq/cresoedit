//! Background Piper TTS playback for chat messages.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use async_channel::Sender;
use creso_speech::synthesize_text;
use gpui_kit::{App, BorrowAppContext, Global, WeakEntity};
use rodio::buffer::SamplesBuffer;
use rodio::{OutputStream, Sink};
use tracing::warn;

use crate::workspace::CresoWorkspace;

/// Which chat message is currently being read aloud (generation guards late callbacks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct TtsTarget {
    pub local_id: u64,
    pub msg_id: u64,
}

/// UI-facing playback lifecycle.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum TtsPlaybackState {
    #[default]
    Idle,
    Synthesizing(TtsTarget),
    Playing(TtsTarget),
}

enum WorkerEvent {
    Playing,
    Done(Result<(), String>),
}

/// Global TTS playback controller observed by the agent conversation UI.
pub(crate) struct TtsPlayer {
    state: TtsPlaybackState,
    generation: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl Global for TtsPlayer {}

impl TtsPlayer {
    pub(crate) fn init(cx: &mut App) {
        cx.set_global(Self {
            state: TtsPlaybackState::Idle,
            generation: Arc::new(AtomicU64::new(0)),
            stop: Arc::new(AtomicBool::new(false)),
        });
    }

    pub(crate) const fn is_active_for(&self, local_id: u64, msg_id: u64) -> bool {
        match self.state {
            TtsPlaybackState::Synthesizing(t) | TtsPlaybackState::Playing(t) => {
                t.local_id == local_id && t.msg_id == msg_id
            }
            TtsPlaybackState::Idle => false,
        }
    }

    /// Stops current playback, or starts reading `text` with `model_id`.
    ///
    /// Must not call back into the active [`CresoWorkspace`] on the calling stack —
    /// callers already hold that entity's context. Status toasts are delivered only
    /// from the async completion path.
    pub(crate) fn toggle_speak(
        workspace: WeakEntity<CresoWorkspace>,
        local_id: u64,
        msg_id: u64,
        text: String,
        model_id: String,
        cx: &mut App,
    ) -> ToggleSpeak {
        let target = TtsTarget { local_id, msg_id };
        if cx.global::<Self>().is_active_for(local_id, msg_id) {
            Self::stop(cx);
            return ToggleSpeak::Stopped;
        }

        Self::stop(cx);
        let (generation, stop, generation_flag) = cx.update_global::<Self, _>(|player, _| {
            let next = player.generation.fetch_add(1, Ordering::SeqCst) + 1;
            player.stop.store(false, Ordering::SeqCst);
            player.state = TtsPlaybackState::Synthesizing(target);
            (next, player.stop.clone(), player.generation.clone())
        });

        let (tx, rx) = async_channel::bounded::<WorkerEvent>(2);
        if let Err(err) = std::thread::Builder::new()
            .name(String::from("creso-tts"))
            .spawn(move || {
                let result = catch_unwind(AssertUnwindSafe(|| {
                    worker_run(&model_id, &text, &stop, &tx);
                }));
                if let Err(panic) = result {
                    let message = panic_message(&panic);
                    warn!(%message, "TTS worker panicked");
                    let _ = tx.send_blocking(WorkerEvent::Done(Err(message)));
                }
            })
        {
            clear_if_generation(cx, generation);
            return ToggleSpeak::Failed(format!("TTS failed to start: {err}"));
        }

        cx.spawn(async move |cx| {
            while let Ok(event) = rx.recv().await {
                if generation_flag.load(Ordering::SeqCst) != generation {
                    continue;
                }
                match event {
                    WorkerEvent::Playing => {
                        cx.update(|cx| {
                            cx.update_global::<Self, _>(|player, _| {
                                if player.generation.load(Ordering::SeqCst) == generation {
                                    player.state = TtsPlaybackState::Playing(target);
                                }
                            });
                        });
                    }
                    WorkerEvent::Done(result) => {
                        cx.update(|cx| {
                            match result {
                                Ok(()) => {
                                    let _ = workspace.update(cx, |this, _| {
                                        this.set_info(String::from("Finished reading aloud."));
                                    });
                                }
                                Err(err) => {
                                    warn!(%err, "TTS failed");
                                    let message = err;
                                    let _ = workspace.update(cx, |this, _| {
                                        this.set_info(format!("TTS failed: {message}"));
                                    });
                                }
                            }
                            clear_if_generation(cx, generation);
                        });
                        break;
                    }
                }
            }
        })
        .detach();

        ToggleSpeak::Started
    }

    pub(crate) fn stop(cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        cx.update_global::<Self, _>(|player, _| {
            player.generation.fetch_add(1, Ordering::SeqCst);
            player.stop.store(true, Ordering::SeqCst);
            player.state = TtsPlaybackState::Idle;
        });
    }
}

/// Immediate result of [`TtsPlayer::toggle_speak`] for the calling UI to toast.
#[derive(Debug)]
pub(crate) enum ToggleSpeak {
    Started,
    Stopped,
    Failed(String),
}

fn clear_if_generation(cx: &mut App, generation: u64) {
    if !cx.has_global::<TtsPlayer>() {
        return;
    }
    cx.update_global::<TtsPlayer, _>(|player, _| {
        if player.generation.load(Ordering::SeqCst) == generation {
            player.state = TtsPlaybackState::Idle;
        }
    });
}

fn panic_message(payload: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<String>() {
        return message.clone();
    }
    if let Some(message) = payload.downcast_ref::<&str>() {
        return (*message).to_owned();
    }
    String::from("internal TTS panic")
}

fn worker_run(model_id: &str, text: &str, stop: &AtomicBool, tx: &Sender<WorkerEvent>) {
    if stop.load(Ordering::SeqCst) {
        let _ = tx.send_blocking(WorkerEvent::Done(Ok(())));
        return;
    }

    let audio = match synthesize_text(model_id, text) {
        Ok(audio) => audio,
        Err(err) => {
            let _ = tx.send_blocking(WorkerEvent::Done(Err(err.to_string())));
            return;
        }
    };

    if stop.load(Ordering::SeqCst) || audio.samples.is_empty() {
        let _ = tx.send_blocking(WorkerEvent::Done(Ok(())));
        return;
    }

    let _ = tx.send_blocking(WorkerEvent::Playing);
    let result = play_samples(audio.samples, audio.sample_rate, stop);
    let _ = tx.send_blocking(WorkerEvent::Done(result));
}

#[expect(
    clippy::disallowed_methods,
    reason = "only called from background executor tasks or worker threads"
)]
fn play_samples(samples: Vec<f32>, sample_rate: u32, stop: &AtomicBool) -> Result<(), String> {
    if sample_rate == 0 {
        return Err(String::from("invalid sample rate"));
    }
    let (_stream, handle) =
        OutputStream::try_default().map_err(|err| format!("audio output unavailable: {err}"))?;
    let sink = Sink::try_new(&handle).map_err(|err| format!("audio sink unavailable: {err}"))?;
    sink.append(SamplesBuffer::new(1, sample_rate, samples));

    loop {
        if stop.load(Ordering::SeqCst) {
            sink.stop();
            return Ok(());
        }
        if sink.empty() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
