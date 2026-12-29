//! Dictating into the message field: the transcript joins whatever is written there by then.

use creso_kit::TestAppContext;
use creso_kit::component::speech::SpeechEvent;

use super::super::fixture::{Harness, OpenFile};

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_dictation_keeps_text_written_before_and_while_it_runs(cx: &mut TestAppContext) {
    let harness = boot_with_chat("dictation_keeps_text", cx);

    write(&harness, "Before.", cx);
    speak(&harness, SpeechEvent::Started, cx);
    speak(&harness, SpeechEvent::Final("Spoken one.".into()), cx);
    assert_eq!(draft(&harness, cx), "Before. Spoken one.");

    speak(&harness, SpeechEvent::Started, cx);
    write(&harness, " Typed.", cx);
    speak(&harness, SpeechEvent::Final("Spoken two.".into()), cx);
    assert_eq!(
        draft(&harness, cx),
        "Before. Spoken one. Typed. Spoken two."
    );
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_dictation_into_an_empty_field_keeps_text_typed_meanwhile(cx: &mut TestAppContext) {
    let harness = boot_with_chat("dictation_into_empty_field", cx);
    speak(&harness, SpeechEvent::Started, cx);
    write(&harness, "Typed.", cx);
    speak(&harness, SpeechEvent::Final("Spoken.".into()), cx);
    assert_eq!(draft(&harness, cx), "Typed. Spoken.");
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn discarding_a_dictation_keeps_text_typed_meanwhile(cx: &mut TestAppContext) {
    let harness = boot_with_chat("dictation_discarded", cx);
    speak(&harness, SpeechEvent::Started, cx);
    write(&harness, "Typed.", cx);
    speak(&harness, SpeechEvent::Cancelled, cx);
    assert_eq!(draft(&harness, cx), "Typed.");
}

/// The message field is on screen only while a chat is open.
fn boot_with_chat(scenario: &str, cx: &TestAppContext) -> Harness {
    let harness = Harness::boot(scenario, OpenFile::Main, cx);
    harness.update_workspace(cx, |ws, window, cx| {
        let added = ws
            .agent_panel
            .update(cx, |panel, cx| panel.add_idle_chats_for_perf(1, cx));
        assert!(added, "no chat is open");
        ws.with_chat(cx, |chat, cx| chat.focus_agent_prompt_input(window, cx));
    });
    cx.run_until_parked();
    harness
}

/// Types `text` and checks that it arrived in the message field.
fn write(harness: &Harness, text: &str, cx: &mut TestAppContext) {
    let expected = format!("{}{text}", draft(harness, cx));
    cx.simulate_input(harness.window, text);
    cx.run_until_parked();
    assert_eq!(draft(harness, cx), expected);
}

/// Reports `event` the way a running dictation does.
fn speak(harness: &Harness, event: SpeechEvent, cx: &TestAppContext) {
    harness.update_workspace(cx, |ws, _, cx| {
        let speech = ws.chat().agent_state(cx).speech_state.clone();
        speech.update(cx, |_, cx| cx.emit(event));
    });
    cx.run_until_parked();
}

fn draft(harness: &Harness, cx: &TestAppContext) -> String {
    harness.read_workspace(cx, |ws, cx| {
        ws.chat()
            .agent_state(cx)
            .prompt_input
            .read(cx)
            .value()
            .to_string()
    })
}
