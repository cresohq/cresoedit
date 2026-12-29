//! Typing an `@` file mention in the agent composer (#147): the menu renders itself and the
//! panel around it, never the cached chat timeline above the composer. The menu floats over the
//! timeline, so its changing height does not resize the timeline's slot either.

use creso_kit::TestAppContext;

use super::super::fixture::{Harness, OpenFile, check};

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_a_file_mention(cx: &mut TestAppContext) {
    let harness = Harness::boot("typing_a_file_mention", OpenFile::Main, cx);
    let mut added = false;
    harness.update_workspace(cx, |workspace, window, cx| {
        added = workspace
            .agent_panel
            .update(cx, |panel, cx| panel.add_idle_chats_for_perf(1, cx));
        workspace.with_chat(cx, |chat, cx| chat.focus_agent_prompt_input(window, cx));
    });
    assert!(added, "the agent dock has no project or provider");

    let counts = harness.measure(cx, |cx, window| {
        for text in ["@", "m", "a", "i", "n"] {
            cx.simulate_input(window, text);
            cx.run_until_parked();
        }
    });
    let entries = harness.read_workspace(cx, |workspace, cx| {
        workspace
            .agent_panel
            .read(cx)
            .file_menu_entries_for_perf(cx)
    });
    assert!(entries > 0, "the @ menu did not open: {counts:?}");
    // The first keystroke after focusing draws the whole window once (`CresoWorkspace`); the
    // menu itself must not add timeline renders.
    let timeline = counts.get("TimelineView").copied().unwrap_or_default();
    let window_frames = counts.get("CresoWorkspace").copied().unwrap_or_default();
    assert!(
        timeline <= window_frames,
        "typing a mention rendered the timeline: {counts:?}"
    );
    check("typing_a_file_mention", &counts);

    // Enter attaches the selected file as a chip instead of sending the prompt.
    cx.simulate_keystrokes(harness.window, "enter");
    cx.run_until_parked();
    let (text, tokens, chips) = composer(&harness, cx);
    assert!(text.starts_with("@main.rs "), "no chip in {text:?}");
    assert_eq!((tokens, chips), (1, 1), "the chip was not registered");

    // Escape closes the menu and keeps the typed `@`.
    for text in ["@", "l"] {
        cx.simulate_input(harness.window, text);
        cx.run_until_parked();
    }
    assert!(
        menu_entries(&harness, cx) > 0,
        "the second menu did not open"
    );
    cx.simulate_keystrokes(harness.window, "escape");
    cx.run_until_parked();
    assert_eq!(menu_entries(&harness, cx), 0, "Escape left the menu open");
    let (text, tokens, _) = composer(&harness, cx);
    assert!(text.ends_with(" @l"), "Escape changed the text: {text:?}");
    assert_eq!(tokens, 1);

    // With the setting off, `@` stays plain text.
    harness.update_workspace(cx, |workspace, _, cx| {
        workspace.config.agent_file_mentions = false;
        workspace.with_chat(cx, |chat, cx| chat.sync_agent_panel_config(cx));
    });
    for text in [" ", "@", "m"] {
        cx.simulate_input(harness.window, text);
        cx.run_until_parked();
    }
    assert_eq!(menu_entries(&harness, cx), 0, "the menu opened while off");
}

fn menu_entries(harness: &Harness, cx: &TestAppContext) -> usize {
    harness.read_workspace(cx, |workspace, cx| {
        workspace
            .agent_panel
            .read(cx)
            .file_menu_entries_for_perf(cx)
    })
}

fn composer(harness: &Harness, cx: &TestAppContext) -> (String, usize, usize) {
    harness.read_workspace(cx, |workspace, cx| {
        workspace.agent_panel.read(cx).composer_for_perf(cx)
    })
}
