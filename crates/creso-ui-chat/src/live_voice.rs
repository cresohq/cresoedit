//! The voice of Live, shared by the calls of the phone app and by replies that are read aloud.
//!
//! Unused means free: nothing exists here until somebody needs the voice first.

use std::sync::Arc;

use creso_core::AppConfig;
use creso_kit::{App, Global};
use creso_live::LiveCalls;

use crate::config;

struct LiveCallService(Arc<LiveCalls>);

impl Global for LiveCallService {}

/// The calls and the voice, made when somebody needs them first.
pub fn calls(cx: &mut App) -> Arc<LiveCalls> {
    if !cx.has_global::<LiveCallService>() {
        let calls = LiveCalls::default();
        if let Some(config) = config(cx) {
            calls.set_voice(config.voice.as_deref(), config.voice_speed);
        }
        cx.set_global(LiveCallService(Arc::new(calls)));
    }
    Arc::clone(&cx.global::<LiveCallService>().0)
}

/// Applies the settings of the voice to one that is in use. A later one starts with them.
pub fn apply(config: &AppConfig, cx: &App) {
    if let Some(service) = cx.try_global::<LiveCallService>() {
        service
            .0
            .set_voice(config.voice.as_deref(), config.voice_speed);
    }
}

/// Ends the running call. A reply that is read aloud here goes on.
pub fn end_call(cx: &App) {
    stop_with(LiveCalls::end_call, cx);
}

/// Ends the running call and reading aloud, and frees the voice.
pub(crate) fn free_voice(cx: &App) {
    stop_with(LiveCalls::stop, cx);
}

fn stop_with(stop: fn(&LiveCalls), cx: &App) {
    if let Some(service) = cx.try_global::<LiveCallService>() {
        let calls = Arc::clone(&service.0);
        // Waits for the voice program to end.
        cx.background_executor()
            .spawn(async move { stop(&calls) })
            .detach();
    }
}
