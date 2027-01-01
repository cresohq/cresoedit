//! Dictation.

use std::path::Path;

use creso_chats_client::copy::ChatKey;
use creso_kit::component::speech::{SpeechEvent, SpeechState};
use creso_kit::{AppContext, Entity, Subscription, Window};
use creso_speech::{SpeechLanguage, SpeechModelSpec, model_path, model_spec};

use super::dictation_text::insert_transcript;
use super::{AgentPanelState, SpeechCancelMode};
use crate::speech_models::{DictationModel, SpeechModels};
use crate::whisper_recognizer::{
    WHISPER_STOP_TAIL, WHISPER_STOP_TIMEOUT, WhisperDictation, WhisperRecognizer,
};
use crate::{Chat, ChatContext, ChatSettingsPage};

impl AgentPanelState {
    /// Rebuilds the dictation pipeline for the workspace's current speech settings.
    fn rebuild_speech_state(
        config: &creso_core::AppConfig,
        window: &Window,
        cx: &mut ChatContext<'_>,
    ) -> (Entity<SpeechState>, Subscription) {
        let locale = persisted_speech_locale(config.speech_locale.as_deref());
        Self::new_speech_state(&config.speech_model, locale, window, cx)
    }

    pub(super) fn new_speech_state(
        model_id: &str,
        locale: Option<&'static str>,
        window: &Window,
        cx: &mut ChatContext<'_>,
    ) -> (Entity<SpeechState>, Subscription) {
        let model_id = model_id.to_owned();
        let state = cx.new(|cx| {
            let path = model_spec(&model_id)
                .or_else(|| model_spec(creso_speech::DEFAULT_MODEL_ID))
                .map_or_default(model_path);
            let recognizer = WhisperRecognizer::new(path, SpeechLanguage::from_locale(locale), cx);
            SpeechState::new(cx)
                .system_fallback(false)
                .stop_timeout(WHISPER_STOP_TIMEOUT)
                .stop_tail(WHISPER_STOP_TAIL)
                .recognizer(recognizer)
        });
        let events = cx.subscribe_in(&state, window, |this, _, event, window, cx| {
            this.handle_agent_speech_event(event, window, cx);
        });
        (state, events)
    }
}

impl Chat {
    fn rebuild_agent_speech_state(&self, window: &Window, cx: &mut ChatContext<'_>) {
        let speech = AgentPanelState::rebuild_speech_state(self.config(), window, cx);
        self.panel().update(cx, |panel, cx| {
            (panel.state.speech_state, panel.state.speech_sub) = speech;
            panel.rebind_speech_ui(cx);
            cx.notify();
        });
    }

    pub(crate) fn set_agent_speech_locale(
        &mut self,
        locale: Option<&'static str>,
        window: &Window,
        cx: &mut ChatContext<'_>,
    ) {
        if self.agent_state(cx).speech_locale != locale
            && !self
                .agent_state(cx)
                .speech_state
                .read(cx)
                .status()
                .is_active()
        {
            self.config_mut().speech_locale = locale.map(str::to_owned);
            self.save_config(cx);
            self.update_agent_state(cx, |agents| agents.speech_locale = locale);
            self.rebuild_agent_speech_state(window, cx);
            cx.notify();
        }
    }

    /// Selects the active local Whisper model id and rebuilds when installed.
    pub fn set_speech_model(&mut self, model_id: &str, window: &Window, cx: &mut ChatContext<'_>) {
        if self.config().speech_model == model_id
            || self
                .agent_state(cx)
                .speech_state
                .read(cx)
                .status()
                .is_active()
        {
            return;
        }
        model_id.clone_into(&mut self.config_mut().speech_model);
        self.save_config(cx);
        self.rebuild_agent_speech_state(window, cx);
        cx.notify();
    }

    /// Downloads a Whisper model and selects it when the selected one cannot be used.
    pub fn download_speech_model(
        &mut self,
        spec: &'static SpeechModelSpec,
        window: &Window,
        cx: &mut ChatContext<'_>,
    ) {
        if cx
            .global::<SpeechModels>()
            .download_selects(&self.config().speech_model)
        {
            self.set_speech_model(spec.id, window, cx);
        }
        SpeechModels::install(spec, cx);
    }

    /// Saves the dictation vocabulary typed in Settings; the next take uses it.
    pub fn set_speech_vocabulary(&mut self, vocabulary: Vec<String>, cx: &mut ChatContext<'_>) {
        if self.config().speech_vocabulary == vocabulary {
            return;
        }
        WhisperDictation::set_vocabulary(&vocabulary, cx);
        self.config_mut().speech_vocabulary = vocabulary;
        self.save_config(cx);
    }

    /// Starts or stops dictation, or sends the user to Settings when no Whisper model is
    /// downloaded. Checks the disk first when needed.
    pub(crate) fn toggle_dictation(&mut self, window: &mut Window, cx: &mut ChatContext<'_>) {
        let speech = self.agent_state(cx).speech_state.clone();
        if speech.read(cx).status().is_active() {
            speech.update(cx, SpeechState::toggle);
            return;
        }
        let model = self.config().speech_model.clone();
        match cx.global::<SpeechModels>().dictation_model(&model) {
            DictationModel::Ready(id) => {
                self.set_speech_model(id, window, cx);
                // Selecting another model replaced the speech state.
                let speech = self.agent_state(cx).speech_state.clone();
                crate::read_aloud::make_way_for_dictation(cx, |cx| {
                    speech.update(cx, |speech, cx| {
                        speech.start(cx);
                        speech.status().is_active()
                    })
                });
            }
            DictationModel::Checking => {
                let probe = SpeechModels::ensure_probed(cx);
                cx.spawn_in(window, async move |this, cx| {
                    probe.await;
                    this.update_in(cx, |this, window, cx| {
                        if !cx.global::<SpeechModels>().status(&model).is_checking() {
                            this.toggle_dictation(window, cx);
                        }
                    })
                })
                .detach();
            }
            DictationModel::Downloading => {
                self.set_info(tr!("agents.speech.the_whisper_model_is_still_downloading"));
                cx.notify();
            }
            DictationModel::Missing => {
                self.open_settings_page(ChatSettingsPage::Speech, window, cx);
                self.set_info(tr!("agents.speech.download_a_whisper_model_to_dictate"));
            }
        }
    }

    /// Opens Settings → Speech at the voice download and reading switch.
    pub(crate) fn open_voice_settings(&mut self, window: &mut Window, cx: &mut ChatContext<'_>) {
        self.open_settings_page(ChatSettingsPage::Voice, window, cx);
    }

    fn handle_agent_speech_event(
        &mut self,
        event: &SpeechEvent,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        match event {
            SpeechEvent::Started => {
                self.set_info(tr!("agents.speech.recording_stop_to_transcribe"));
            }
            // Whisper only commits on stop; keep the prompt stable while recording.
            SpeechEvent::Partial(_) => return,
            SpeechEvent::Final(text) if self.keep_left_dictation(text.as_ref(), cx) => {}
            SpeechEvent::Final(text) => {
                self.apply_dictation_text(text.as_ref(), window, cx);
                if let Some(session_id) =
                    self.update_agent_state(cx, |agents| agents.speech_send_after_final.take())
                {
                    self.send_agent_prompt(session_id, false, window, cx);
                }
            }
            SpeechEvent::Cancelled => {
                self.forget_dictation_target(cx);
                let mode = self.update_agent_state(cx, |agents| {
                    std::mem::take(&mut agents.speech_cancel_mode)
                });
                if mode == SpeechCancelMode::Discard {
                    self.set_info(tr!("agents.speech.dictation_discarded"));
                }
            }
            SpeechEvent::Error(err) => {
                self.forget_dictation_target(cx);
                self.set_error(tr!("agents.speech.dictation_failed", err));
            }
        }
        cx.notify();
    }

    fn forget_dictation_target(&self, cx: &mut ChatContext<'_>) {
        self.update_agent_state(cx, |agents| {
            agents.speech_send_after_final = None;
            agents.dictation_project = None;
        });
    }

    /// The window leaves `project` while the user dictates for it: what was said so far goes to the
    /// draft there, and nothing is sent.
    pub(super) fn leave_dictation(&self, project: &Path, cx: &mut ChatContext<'_>) {
        let speech = self.agent_state(cx).speech_state.clone();
        let status = speech.read(cx).status();
        if !status.is_active() {
            return;
        }
        self.update_agent_state(cx, |agents| {
            agents.speech_send_after_final = None;
            let target = &mut agents.dictation_project;
            target.get_or_insert_with(|| project.to_path_buf());
        });
        if status.is_capturing() {
            speech.update(cx, SpeechState::stop);
        }
    }

    /// Adds a transcript to the draft of the project it was dictated for. Returns `false` when the
    /// composer holds that draft.
    fn keep_left_dictation(&self, text: &str, cx: &mut ChatContext<'_>) -> bool {
        self.update_agent_state(cx, |agents| {
            let Some(project) = agents.dictation_project.take() else {
                return false;
            };
            if agents.draft_project.as_ref() == Some(&project) {
                return false;
            }
            agents.add_to_left_draft(project, text);
            true
        })
    }

    fn apply_dictation_text(&mut self, text: &str, window: &mut Window, cx: &mut ChatContext<'_>) {
        self.agent_state(cx)
            .prompt_input
            .clone()
            .update(cx, |input, cx| insert_transcript(input, text, window, cx));
        self.set_info(tr!("agents.speech.dictation_added"));
    }

    /// Ends an in-progress dictation without its transcript.
    ///
    /// Send/queue already captured the dictated text; leaving the mic open would
    /// keep recording into a cleared input.
    pub(super) fn stop_agent_dictation_for_send(&self, cx: &mut ChatContext<'_>) {
        if !self
            .agent_state(cx)
            .speech_state
            .read(cx)
            .status()
            .is_active()
        {
            return;
        }
        self.update_agent_state(cx, |agents| {
            agents.speech_cancel_mode = SpeechCancelMode::KeepForSend;
        });
        self.agent_state(cx)
            .speech_state
            .clone()
            .update(cx, SpeechState::cancel);
    }

    /// While dictation is recording/transcribing, stop first and send once Final arrives.
    pub(super) fn defer_send_until_local_transcript(
        &mut self,
        chat_key: ChatKey,
        cx: &mut ChatContext<'_>,
    ) -> bool {
        let status = self.agent_state(cx).speech_state.read(cx).status();
        if !status.is_active() {
            return false;
        }
        self.update_agent_state(cx, |agents| agents.speech_send_after_final = Some(chat_key));
        if status.is_capturing() {
            self.agent_state(cx)
                .speech_state
                .clone()
                .update(cx, SpeechState::stop);
        }
        self.set_info(tr!("agents.speech.transcribing_then_sending"));
        cx.notify();
        true
    }
}

/// Maps a persisted locale string to the static tags used by the dictation UI.
pub(super) fn persisted_speech_locale(raw: Option<&str>) -> Option<&'static str> {
    match raw {
        Some("de-DE") => Some("de-DE"),
        Some("en-US") => Some("en-US"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_only_supported_system_locales() {
        assert_eq!(persisted_speech_locale(Some("de-DE")), Some("de-DE"));
        assert_eq!(persisted_speech_locale(Some("en-US")), Some("en-US"));
        assert_eq!(persisted_speech_locale(Some("fr-FR")), None);
        assert_eq!(persisted_speech_locale(None), None);
    }
}
