//! Dictation.

use creso_agents::LocalSessionId;
use creso_core::SpeechEngine;
use creso_speech::{SpeechLanguage, model_path, model_spec};
use gpui_kit::component::input::InputContent;
use gpui_kit::component::speech::{SpeechEvent, SpeechState, SystemRecognizer};
use gpui_kit::{AppContext, Context, Entity, Subscription, Window};

use super::inline_attachments::with_preserved_tokens;
use super::{AgentPanelState, SpeechCancelMode};
use crate::speech_models::{SpeechModelState, SpeechModels};
use crate::whisper_recognizer::{
    WHISPER_STOP_TAIL, WHISPER_STOP_TIMEOUT, WhisperDictation, WhisperRecognizer,
};
use crate::workspace::CresoWorkspace;

impl AgentPanelState {
    /// Rebuilds the dictation pipeline for the workspace's current speech settings.
    fn rebuild_speech_state(
        config: &creso_core::AppConfig,
        window: &Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> (Entity<SpeechState>, Subscription) {
        let locale = persisted_speech_locale(config.speech_locale.as_deref());
        Self::new_speech_state(
            config.dictation_engine(),
            &config.speech_model,
            locale,
            window,
            cx,
        )
    }

    pub(super) fn new_speech_state(
        engine: SpeechEngine,
        model_id: &str,
        locale: Option<&'static str>,
        window: &Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> (Entity<SpeechState>, Subscription) {
        let model_id = model_id.to_owned();
        let state = cx.new(|cx| {
            let speech = SpeechState::new(cx);
            match engine {
                SpeechEngine::Local => {
                    let path = model_spec(&model_id)
                        .or_else(|| model_spec(creso_speech::DEFAULT_MODEL_ID))
                        .map_or_default(model_path);
                    // The dictation language menu pins Whisper to DE/EN; "System" auto-detects.
                    let recognizer =
                        WhisperRecognizer::new(path, SpeechLanguage::from_locale(locale), cx);
                    speech
                        .system_fallback(false)
                        .stop_timeout(WHISPER_STOP_TIMEOUT)
                        .stop_tail(WHISPER_STOP_TAIL)
                        .recognizer(recognizer)
                }
                SpeechEngine::System => {
                    if let Some(locale) = locale {
                        speech.recognizer(SystemRecognizer::new().locale(locale.to_owned()))
                    } else {
                        speech
                    }
                }
            }
        });
        let events = cx.subscribe_in(&state, window, |this, _, event, window, cx| {
            this.handle_agent_speech_event(event, window, cx);
        });
        (state, events)
    }
}

impl CresoWorkspace {
    fn rebuild_agent_speech_state(&self, window: &Window, cx: &mut Context<'_, Self>) {
        let speech = AgentPanelState::rebuild_speech_state(&self.config, window, cx);
        self.agent_panel.update(cx, |panel, cx| {
            (panel.state.speech_state, panel.state.speech_sub) = speech;
            panel.rebind_speech_ui(cx);
            cx.notify();
        });
    }

    pub(crate) fn set_agent_speech_locale(
        &mut self,
        locale: Option<&'static str>,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.agent_state(cx).speech_locale != locale
            && !self
                .agent_state(cx)
                .speech_state
                .read(cx)
                .status()
                .is_active()
        {
            self.config.speech_locale = locale.map(str::to_owned);
            self.persist_config_async(cx);
            self.update_agent_state(cx, |agents| agents.speech_locale = locale);
            self.rebuild_agent_speech_state(window, cx);
            cx.notify();
        }
    }

    /// Switches dictation engine and rebuilds the recognizer when idle.
    pub(crate) fn set_speech_engine(
        &mut self,
        engine: SpeechEngine,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.config.speech_engine == engine
            || self
                .agent_state(cx)
                .speech_state
                .read(cx)
                .status()
                .is_active()
        {
            return;
        }
        self.config.speech_engine = engine;
        self.persist_config_async(cx);
        self.rebuild_agent_speech_state(window, cx);
        cx.notify();
    }

    /// Selects the active local Whisper model id and rebuilds when installed.
    pub(crate) fn set_speech_model(
        &mut self,
        model_id: &str,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.config.speech_model == model_id
            || self
                .agent_state(cx)
                .speech_state
                .read(cx)
                .status()
                .is_active()
        {
            return;
        }
        model_id.clone_into(&mut self.config.speech_model);
        self.persist_config_async(cx);
        if self.config.dictation_engine() == SpeechEngine::Local {
            self.rebuild_agent_speech_state(window, cx);
        }
        cx.notify();
    }

    /// Saves the dictation vocabulary typed in Settings; the next take uses it.
    pub(crate) fn set_speech_vocabulary(
        &mut self,
        vocabulary: Vec<String>,
        cx: &mut Context<'_, Self>,
    ) {
        if self.config.speech_vocabulary == vocabulary {
            return;
        }
        WhisperDictation::set_vocabulary(&vocabulary, cx);
        self.config.speech_vocabulary = vocabulary;
        self.persist_config_async(cx);
    }

    /// Starts or stops Local Whisper dictation, or sends the user to Settings
    /// when the model is not downloaded. Checks the disk first when needed.
    pub(crate) fn toggle_local_dictation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let speech = self.agent_state(cx).speech_state.clone();
        if speech.read(cx).status().is_active() {
            speech.update(cx, SpeechState::toggle);
            return;
        }
        let model = self.config.speech_model.clone();
        match cx.global::<SpeechModels>().status(&model) {
            SpeechModelState::Installed => speech.update(cx, SpeechState::toggle),
            SpeechModelState::Checking => {
                let probe = SpeechModels::ensure_probed(cx);
                cx.spawn_in(window, async move |this, cx| {
                    probe.await;
                    this.update_in(cx, |this, window, cx| {
                        if !cx.global::<SpeechModels>().status(&model).is_checking() {
                            this.toggle_local_dictation(window, cx);
                        }
                    })
                })
                .detach();
            }
            _ => self.open_speech_settings(window, cx),
        }
    }

    /// Makes `model_id` the dictation model, or opens Settings to download it.
    pub(crate) fn choose_local_speech_model(
        &mut self,
        model_id: &'static str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match cx.global::<SpeechModels>().status(model_id) {
            SpeechModelState::Installed => self.set_speech_model(model_id, window, cx),
            // The menu started the disk check when it opened; it lands within
            // milliseconds, so a click this early only happens on a stalled disk.
            SpeechModelState::Checking => {}
            _ => self.open_speech_settings(window, cx),
        }
    }

    /// Opens Settings → Speech (used when Local Whisper has no model yet).
    pub(crate) fn open_speech_settings(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.open_settings_modal(window, cx);
        self.set_settings_category(crate::settings_modal::SettingsCategory::Speech, window, cx);
    }

    fn handle_agent_speech_event(
        &mut self,
        event: &SpeechEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let local = self.config.dictation_engine() == SpeechEngine::Local;
        match event {
            SpeechEvent::Started => {
                let speech_prefix = self.agent_state(cx).prompt_input.read(cx).content();
                self.update_agent_state(cx, |agents| agents.speech_prefix = speech_prefix);
                self.set_info(if local {
                    "Recording… stop to transcribe."
                } else {
                    "Dictation in progress…"
                });
            }
            SpeechEvent::Partial(text) => {
                if local {
                    // Local Whisper only commits on stop; keep the prompt stable while recording.
                    return;
                }
                self.apply_dictation_text(text.as_ref(), false, window, cx);
            }
            SpeechEvent::Final(text) => {
                self.apply_dictation_text(text.as_ref(), true, window, cx);
                if let Some(session_id) =
                    self.update_agent_state(cx, |agents| agents.speech_send_after_final.take())
                {
                    self.send_agent_prompt(session_id, false, window, cx);
                }
            }
            SpeechEvent::Cancelled => {
                self.update_agent_state(cx, |agents| agents.speech_send_after_final = None);
                let restore = self.update_agent_state(cx, |agents| {
                    std::mem::replace(&mut agents.speech_prefix, InputContent::new(""))
                });
                let mode = self.update_agent_state(cx, |agents| {
                    std::mem::take(&mut agents.speech_cancel_mode)
                });
                if mode == SpeechCancelMode::RestorePrompt {
                    self.agent_state(cx)
                        .prompt_input
                        .clone()
                        .update(cx, |input, cx| input.set_value(restore, window, cx));
                    self.set_info("Dictation discarded.");
                }
            }
            SpeechEvent::Error(err) => {
                self.update_agent_state(cx, |agents| agents.speech_send_after_final = None);
                self.update_agent_state(cx, |agents| agents.speech_prefix = InputContent::new(""));
                self.set_error(format!("Dictation failed: {err}"));
            }
        }
        cx.notify();
    }

    fn apply_dictation_text(
        &mut self,
        text: &str,
        is_final: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let combined = dictation_text(self.agent_state(cx).speech_prefix.text().as_ref(), text);
        let content = with_preserved_tokens(&self.agent_state(cx).speech_prefix, combined);
        self.agent_state(cx)
            .prompt_input
            .clone()
            .update(cx, |input, cx| input.set_value(content, window, cx));
        if is_final {
            self.update_agent_state(cx, |agents| agents.speech_prefix = InputContent::new(""));
            self.set_info("Dictation added.");
        }
    }

    /// Ends an in-progress dictation without restoring the prompt prefix.
    ///
    /// Send/queue already captured the dictated text; leaving the mic open would
    /// keep recording into a cleared input.
    pub(super) fn stop_agent_dictation_for_send(&self, cx: &mut Context<'_, Self>) {
        if !self
            .agent_state(cx)
            .speech_state
            .read(cx)
            .status()
            .is_active()
        {
            return;
        }
        self.update_agent_state(cx, |agents| agents.speech_prefix = InputContent::new(""));
        self.update_agent_state(cx, |agents| {
            agents.speech_cancel_mode = SpeechCancelMode::KeepForSend;
        });
        self.agent_state(cx)
            .speech_state
            .clone()
            .update(cx, SpeechState::cancel);
    }

    /// While Local Whisper is recording/transcribing, stop first and send once Final arrives.
    pub(super) fn defer_send_until_local_transcript(
        &mut self,
        local_id: LocalSessionId,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        if self.config.dictation_engine() != SpeechEngine::Local {
            return false;
        }
        let status = self.agent_state(cx).speech_state.read(cx).status();
        if !status.is_active() {
            return false;
        }
        self.update_agent_state(cx, |agents| agents.speech_send_after_final = Some(local_id));
        if status.is_capturing() {
            self.agent_state(cx)
                .speech_state
                .clone()
                .update(cx, SpeechState::stop);
        }
        self.set_info("Transcribing, then sending…");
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

fn dictation_text(prefix: &str, transcript: &str) -> String {
    let transcript = transcript.trim();
    if transcript.is_empty() {
        prefix.to_owned()
    } else if prefix.is_empty() || prefix.ends_with(char::is_whitespace) {
        format!("{prefix}{transcript}")
    } else {
        format!("{prefix} {transcript}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_dictation_without_altering_the_existing_prefix() {
        assert_eq!(dictation_text("Before", "   "), "Before");
        assert_eq!(dictation_text("", " Hello "), "Hello");
        assert_eq!(dictation_text("Before", " Hello "), "Before Hello");
        assert_eq!(dictation_text("Before\n", " Hello "), "Before\nHello");
    }

    #[test]
    fn restores_only_supported_system_locales() {
        assert_eq!(persisted_speech_locale(Some("de-DE")), Some("de-DE"));
        assert_eq!(persisted_speech_locale(Some("en-US")), Some("en-US"));
        assert_eq!(persisted_speech_locale(Some("fr-FR")), None);
        assert_eq!(persisted_speech_locale(None), None);
    }
}
