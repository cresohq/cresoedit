//! Render-count scenarios. Each replays one everyday interaction and checks the renders it causes.
//!
//! Scenario names are keys in the baseline files; renaming one needs a baseline update on
//! macOS and on Linux.

// `perf-baseline-linux.json` has no counts for these scenarios yet: record them on Linux with
// `./scripts/perf-check.sh --update`, then drop this `cfg` and the matching
// `cfg(all(feature = "test-support", not(target_os = "linux")))` on the `*_for_perf` hooks in
// `creso-ui-chat` and `cfg(all(test, not(target_os = "linux")))` on `OpenFile::Large` in `fixture.rs`.
// Uses the chat hooks of `chat_tabs`, which `perf-baseline-linux.json` does not cover yet.
#[cfg(not(target_os = "linux"))]
mod chat_mark;
// How the chat reaches the workspace; checks state, not render counts.
mod chat_handle;
// The model picker of a chat whose models are unknown; checks state, not render counts.
mod chat_model_picker;
// The memory of a scrolled chat; checks state, not render counts.
mod chat_memory;
mod chat_read_aloud;
#[cfg(not(target_os = "linux"))]
mod chat_search;
// Uses the chat hooks of `chat_tabs`; a layout check without render counts.
#[cfg(not(target_os = "linux"))]
mod chat_tab_fit;
#[cfg(not(target_os = "linux"))]
mod chat_tabs;
#[cfg(not(target_os = "linux"))]
mod chat_tips;
// Checks that editing restarts the delay and that cancellation protects unsaved work.
mod agent_setup;
mod autosave;
#[cfg(not(target_os = "linux"))]
mod byte_editor;
// What a closed tab leaves in memory; checks state, not render counts.
mod closed_editor;
// The commit box while a commit runs; checks state, not render counts.
mod commit_box;
mod computers;
mod config_notice;
mod delegation;
// Dictating into the message field; checks the text, not render counts. Uses the chat hooks of
// `chat_tabs`.
#[cfg(not(target_os = "linux"))]
mod dictation;
mod dock_resize;
// What stays with a project the window leaves; checks state, not render counts.
mod left_project;
// A layout check without render counts.
mod diff_header_fit;
// The top row of the agent dock; a layout check without render counts.
mod dock_row;
// Where Open Markdown Preview starts; checks the text, not render counts.
mod markdown_position;
mod markdown_resize;
// Environment Manager entry points; checks state, not render counts.
mod environments;
// Commands that edit the document; checks state, not render counts.
mod extension_commands;
// A note open in two windows; checks state, not render counts. The provider is a script.
#[cfg(unix)]
mod extension_documents;
mod extension_fixture;
// Settings → Extensions and Languages; checks state, not render counts.
mod extension_pages;
// The scenarios below, up to `extensions`, are not recorded in `perf-baseline-linux.json` yet:
// record them on Linux with `./scripts/perf-check.sh --update`, then drop these `cfg`s and the
// matching ones on the hooks (`custom_editor/perf.rs`, `extensions/perf.rs`,
// `language_tools/perf.rs`) and on `OpenFile::Binary`/`FileGrid` in `fixture.rs`.
#[cfg(not(target_os = "linux"))]
mod extension_mix;
#[cfg(not(target_os = "linux"))]
mod extension_navigation;
#[cfg(not(target_os = "linux"))]
mod extension_steps;
mod extensions;
#[cfg(not(target_os = "linux"))]
mod file_grid;
#[cfg(not(target_os = "linux"))]
mod file_mentions;
mod focus;
mod git_after_saves;
// Search hits and jumps into folded lines; checks the folds and the scroll, not render counts.
mod fold_reveal;
// **Open** in the Git panel; checks the caret, not render counts.
mod git_open_at_change;
// The Git panel for a repository Git refuses to open; checks state, not render counts.
mod git_untrusted;
// Mouse zoom and dragging in image tabs; checks the layout, not render counts.
mod image_preview;
// Checks the texts, not render counts.
mod interface_language;
mod language_tools;
// Not recorded in `perf-baseline-linux.json` yet (see `chat_tabs` above).
#[cfg(not(target_os = "linux"))]
mod line_commands;
// Typing and scrolling must match the scenarios without conflicts; also checks the staging.
mod merge_conflicts;
mod navigation;
// Setup wizard end-to-end flow; checks state, not render counts.
mod onboarding;
mod outline_setting;
mod outside_change;
mod pilot_manual_tests;
// Menus, archive button, and speaker of the chats in the overview; checks state.
mod overview_chats;
// Settings → Creso Pilot; checks state, not render counts.
mod pilot_settings;
// Next-message suggestions in the agent composer; checks state, takeover, and typing renders.
mod project_focus;
mod prompt_suggestions;
// Checks state, not render counts.
mod project_switch;
mod quick_open_list;
mod remote_files;
mod session_restore;
mod settings_file;
mod shortcuts;
mod terminal_find;
mod terminal_projects;
mod todo_explorer;
// What sits in the upper window corners; a layout check without render counts.
#[cfg(not(target_os = "macos"))]
mod top_corners;
// Turn-undo conflict modal flow; checks state and rendering, not render counts.
mod turn_undo_modal;
// The composer's usage popover; checks state, not render counts. Uses the chat hooks of
// `chat_tabs`.
#[cfg(not(target_os = "linux"))]
mod usage_menu;
// Workspace Profiles; checks state, not render counts.
mod workspace_profiles;

use std::time::Duration;

use creso_kit::component::input::{FoldRange, Position};
use creso_kit::{TestAppContext, VisualTestContext, point, px};

use super::fixture::{Harness, OpenFile, check, swipe};
use crate::actions::{ToggleGitPanel, ToggleOutlinePanel, ToggleSplitEditor};
use creso_extensions::editors::PageSize;

/// Keystrokes or scroll steps per scenario.
const STEPS: usize = 50;

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_single_pane(cx: &mut TestAppContext) {
    let harness = Harness::boot("typing_single_pane", OpenFile::Main, cx);
    let counts = harness.measure(cx, type_characters);
    assert!(harness.focused_text(cx).starts_with(&"a".repeat(STEPS)));
    check("typing_single_pane", &counts);
}

/// A contributed button must share the ordinary typing budget, even with its label visible.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_with_extension_button(cx: &mut TestAppContext) {
    let harness = Harness::boot("typing_with_extension_button", OpenFile::Main, cx);
    harness.update_workspace(cx, |workspace, _, cx| {
        workspace.show_addon_button_for_perf(cx);
    });
    let counts = harness.measure(cx, type_characters);
    assert!(harness.focused_text(cx).starts_with(&"a".repeat(STEPS)));
    assert_eq!(
        harness.read_workspace(cx, |workspace, _| workspace.addon_buttons().len()),
        1
    );
    // A separate baseline would let the extension introduce extra renders.
    if !super::baseline::update_requested() {
        check("typing_single_pane", &counts);
    }
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_split_panes(cx: &mut TestAppContext) {
    let harness = Harness::boot("typing_split_panes", OpenFile::MainAndLong, cx);
    cx.dispatch_action(harness.window, ToggleSplitEditor);
    let panes = harness.read_workspace(cx, |workspace, _| workspace.layout.pane_count());
    assert_eq!(panes, 2, "the split did not open");
    let counts = harness.measure(cx, type_characters);
    assert!(harness.focused_text(cx).starts_with(&"a".repeat(STEPS)));
    check("typing_split_panes", &counts);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_with_git_sidebar(cx: &mut TestAppContext) {
    let harness = Harness::boot("typing_with_git_sidebar", OpenFile::Main, cx);
    cx.dispatch_action(harness.window, ToggleGitPanel);
    harness.focus_editor(cx);
    let counts = harness.measure(cx, type_characters);
    assert!(harness.focused_text(cx).starts_with(&"a".repeat(STEPS)));
    check("typing_with_git_sidebar", &counts);
}

/// Bracket pair colors are computed while the editor lays out, so typing and scrolling with them
/// on must not render more than with them off.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_with_bracket_colors(cx: &mut TestAppContext) {
    let harness = Harness::boot_with(
        "typing_with_bracket_colors",
        OpenFile::Main,
        |config| config.bracket_pair_colors = true,
        cx,
    );
    assert!(harness.focused_editor_has_bracket_colors(cx));
    let counts = harness.measure(cx, |cx, window| {
        for _ in 0..STEPS {
            cx.simulate_input(window, "(");
            cx.run_until_parked();
        }
    });
    assert!(harness.focused_text(cx).starts_with(&"(".repeat(STEPS)));
    check("typing_with_bracket_colors", &counts);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_with_bracket_colors(cx: &mut TestAppContext) {
    let harness = Harness::boot_with(
        "scrolling_with_bracket_colors",
        OpenFile::Long,
        |config| config.bracket_pair_colors = true,
        cx,
    );
    assert!(harness.focused_editor_has_bracket_colors(cx));
    let counts = harness.measure(cx, scroll_editor);
    assert!(
        counts.get("editor_pane").copied().unwrap_or(0) > 0,
        "the scroll did not reach the editor: {counts:?}"
    );
    check("scrolling_with_bracket_colors", &counts);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_with_outline_sidebar(cx: &mut TestAppContext) {
    let harness = Harness::boot("typing_with_outline_sidebar", OpenFile::Main, cx);
    cx.dispatch_action(harness.window, ToggleOutlinePanel);
    harness.focus_editor(cx);
    let counts = harness.measure(cx, type_characters);
    assert!(harness.focused_text(cx).starts_with(&"a".repeat(STEPS)));
    check("typing_with_outline_sidebar", &counts);
}

/// Each step moves the cursor into the next function, so the Outline's highlight moves each time.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn moving_the_cursor_with_outline(cx: &mut TestAppContext) {
    let harness = Harness::boot("moving_the_cursor_with_outline", OpenFile::Long, cx);
    cx.dispatch_action(harness.window, ToggleOutlinePanel);
    harness.focus_editor(cx);
    let counts = harness.measure(cx, |cx, window| {
        for _ in 0..STEPS {
            cx.simulate_keystrokes(window, "down");
            cx.run_until_parked();
        }
    });
    assert!(
        counts.get("OutlineView").copied().unwrap_or(0) > 0,
        "the Outline did not follow the cursor: {counts:?}"
    );
    check("moving_the_cursor_with_outline", &counts);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn moving_the_cursor(cx: &mut TestAppContext) {
    let harness = Harness::boot("moving_the_cursor", OpenFile::Main, cx);
    let counts = harness.measure(cx, |cx, window| {
        for _ in 0..STEPS {
            cx.simulate_keystrokes(window, "right");
            cx.run_until_parked();
        }
    });
    check("moving_the_cursor", &counts);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_the_editor(cx: &mut TestAppContext) {
    let harness = Harness::boot("scrolling_the_editor", OpenFile::Long, cx);
    let counts = harness.measure(cx, scroll_editor);
    assert!(
        counts.get("editor_pane").copied().unwrap_or(0) > 0,
        "the scroll did not reach the editor: {counts:?}"
    );
    check("scrolling_the_editor", &counts);
}

/// Typing with the minimap on, including the picture update once typing pauses.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_with_minimap(cx: &mut TestAppContext) {
    let harness = Harness::boot_with(
        "typing_with_minimap",
        OpenFile::Main,
        |config| config.minimap = true,
        cx,
    );
    let revision_before = settle_minimap(&harness, cx);
    // Autosave writes the file during the measurement. When the system reports that write depends
    // on how busy the machine is, and so would the counts.
    harness.update_workspace(cx, |workspace, _, _| {
        workspace.explorer.drop_watcher_for_perf();
    });
    let counts = harness.measure(cx, |cx, window| {
        type_characters(cx, window);
        cx.executor().advance_clock(MINIMAP_SETTLE);
    });
    assert!(harness.focused_text(cx).starts_with(&"a".repeat(STEPS)));
    assert_ne!(
        settle_minimap(&harness, cx),
        revision_before,
        "the minimap picture was not redrawn after typing"
    );
    check("typing_with_minimap", &counts);
}

/// Scrolling with the minimap on: only the viewport rectangle moves.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_with_minimap(cx: &mut TestAppContext) {
    let harness = Harness::boot_with(
        "scrolling_with_minimap",
        OpenFile::Long,
        |config| config.minimap = true,
        cx,
    );
    settle_minimap(&harness, cx);
    let counts = harness.measure(cx, scroll_editor);
    assert!(
        counts.get("editor_pane").copied().unwrap_or(0) > 0,
        "the scroll did not reach the editor: {counts:?}"
    );
    check("scrolling_with_minimap", &counts);
}

/// Longer than every minimap debounce, so pending picture updates run.
const MINIMAP_SETTLE: Duration = Duration::from_secs(5);

/// Lets the minimap finish its picture and returns the picture's generation.
fn settle_minimap(harness: &Harness, cx: &TestAppContext) -> Option<u64> {
    cx.executor().advance_clock(MINIMAP_SETTLE);
    cx.run_until_parked();
    let generation = harness.read_workspace(cx, |workspace, _| {
        workspace
            .active_focused_doc_id()
            .and_then(|id| workspace.editors.get(&id))
            .and_then(|slot| slot.minimap.picture_generation())
    });
    assert!(generation.is_some(), "the minimap did not draw a picture");
    generation
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_with_sticky_scroll(cx: &mut TestAppContext) {
    // One scope around the whole file keeps a line pinned wherever the scroll ends.
    let harness = sticky_scroll_harness("scrolling_with_sticky_scroll", true, cx);
    let counts = harness.measure(cx, scroll_editor);
    assert!(
        counts.get("editor_pane").copied().unwrap_or(0) > 0,
        "the scroll did not reach the editor: {counts:?}"
    );
    harness.update_focused_editor(cx, |state, _, _| {
        assert!(state.sticky_line_count() > 0, "no line was pinned");
    });
    check("scrolling_with_sticky_scroll", &counts);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_with_sticky_scroll(cx: &mut TestAppContext) {
    let harness = sticky_scroll_harness("typing_with_sticky_scroll", false, cx);
    // Line 85 at the top pins `1..=90`; type on line 95, between the scopes. (Without a grammar,
    // an edit drops the scopes around it, so typing inside one would unpin it.)
    harness.update_focused_editor(cx, |state, window, cx| {
        state.set_cursor_position(Position::new(95, 0), window, cx);
        let line_height = state.line_height().map_or(0.0, f32::from);
        state.set_scroll_y_f64(-85.0 * f64::from(line_height), cx);
    });
    let counts = harness.measure(cx, type_characters);
    assert!(harness.focused_text(cx).contains(&"a".repeat(STEPS)));
    harness.update_focused_editor(cx, |state, _, _| {
        assert!(state.sticky_line_count() > 0, "no line was pinned");
    });
    check("typing_with_sticky_scroll", &counts);
}

/// The long file with sticky scroll on and two nested scopes in every 100 lines, the way a
/// highlighter would report them (the harness has no grammar installed). `whole_file` adds a
/// scope around everything.
fn sticky_scroll_harness(scenario: &str, whole_file: bool, cx: &TestAppContext) -> Harness {
    let harness = Harness::boot_with(
        scenario,
        OpenFile::Long,
        |config| config.sticky_scroll = true,
        cx,
    );
    harness.update_focused_editor(cx, |state, _, cx| {
        let mut scopes: Vec<FoldRange> = whole_file
            .then(|| FoldRange::new(0, 1_999))
            .into_iter()
            .collect();
        for block in 0..20 {
            let start = block * 100 + 1;
            scopes.push(FoldRange::new(start, start + 89));
            scopes.push(FoldRange::new(start + 1, start + 49));
        }
        state.apply_highlighter_fold_candidates(scopes, cx);
        assert!(state.sticky_scroll().is_some(), "sticky scroll is not on");
    });
    harness
}

/// A PDF in a canvas editor tab (as the PDF Viewer extension shows it) scrolled through 40 fake
/// letter pages: only the tab renders per step.
// Not recorded in `perf-baseline.json` (macOS) yet: record it there with
// `./scripts/perf-check.sh --update`, then drop this `cfg`.
#[cfg(target_os = "linux")]
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_a_pdf(cx: &mut TestAppContext) {
    use creso_extensions::editors::{CanvasUpdate, Effect, Overlay, Region, Tone};
    let harness = Harness::boot("scrolling_a_pdf", OpenFile::Main, cx);
    let letter = PageSize {
        width: 612,
        height: 792,
    };
    harness.open_fake_canvas("scrolling_a_pdf", "paper.pdf", vec![letter; 40], cx);
    let view = harness.read_workspace(cx, |workspace, _| {
        crate::workspace::custom_editor::workspace::focused_canvas_for_perf(workspace)
    });
    assert!(view.is_some());
    let selection = (0..40)
        .map(|page| Overlay::Rect {
            region: Region {
                page,
                x: 30.0,
                y: 120.0,
                width: 510.0,
                height: 18.0,
            },
            tone: Tone::Accent,
            filled: true,
        })
        .collect();
    let effect = Effect::new().with_canvas(
        CanvasUpdate::new()
            .with_overlays(selection)
            .with_view_events(true),
    );
    if let Some(view) = view {
        view.update(cx, |view, cx| view.apply_effect_for_perf(effect, cx));
    }
    cx.run_until_parked();
    let counts = harness.measure(cx, scroll_editor);
    assert!(
        counts.get("CustomEditorView").copied().unwrap_or(0) > 0,
        "the scroll did not reach the PDF tab: {counts:?}"
    );
    check("scrolling_a_pdf", &counts);
}

/// A canvas editor tab scrolled through fake pages: only the tab renders per step, and tiles
/// arrive without blocking the scroll.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_a_canvas(cx: &mut TestAppContext) {
    let harness = Harness::boot("scrolling_a_canvas", OpenFile::Main, cx);
    let page = PageSize {
        width: 1200,
        height: 1600,
    };
    harness.open_fake_canvas("scrolling_a_canvas", "picture.ppm", vec![page; 20], cx);
    let counts = harness.measure(cx, scroll_editor);
    assert!(
        counts.get("CustomEditorView").copied().unwrap_or(0) > 0,
        "the scroll did not reach the canvas tab: {counts:?}"
    );
    let (on_screen, drawn) = harness.read_workspace(cx, |workspace, cx| {
        crate::workspace::custom_editor::workspace::canvas_tiles_for_perf(workspace, cx)
    });
    assert!(
        on_screen > 0 && drawn == on_screen,
        "{drawn} of {on_screen} tiles on screen arrived"
    );
    check("scrolling_a_canvas", &counts);
}

/// An image canvas tab while a crop frame or a shape is dragged: the extension answers every
/// pointer move with overlays only, so only the tab renders and no tile is requested again.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn dragging_on_an_image_canvas(cx: &mut TestAppContext) {
    use crate::workspace::custom_editor::workspace as canvas;
    let harness = Harness::boot("dragging_on_an_image_canvas", OpenFile::Main, cx);
    let page = PageSize {
        width: 1200,
        height: 1600,
    };
    harness.open_fake_canvas("dragging_on_an_image_canvas", "picture.ppm", vec![page], cx);
    let requests = harness.read_workspace(cx, canvas::canvas_tile_requests_for_perf);
    assert!(requests > 0, "the image canvas drew no tiles");
    let view = harness.read_workspace(cx, |workspace, _| {
        canvas::focused_canvas_for_perf(workspace)
    });
    let counts = harness.measure(cx, |cx, _| {
        for step in 0..STEPS {
            let effect = drag_effect(step);
            if let Some(view) = &view {
                view.update(cx, |view, cx| view.apply_effect_for_perf(effect, cx));
            }
            cx.run_until_parked();
        }
    });
    assert!(
        counts.get("CustomEditorView").copied().unwrap_or(0) > 0,
        "the drag did not reach the canvas tab: {counts:?}"
    );
    let after = harness.read_workspace(cx, canvas::canvas_tile_requests_for_perf);
    assert_eq!(after, requests, "dragging requested tiles again");
    check("dragging_on_an_image_canvas", &counts);
}

/// The overlays an image editor sends for one pointer move of a drag: a frame and a label.
fn drag_effect(step: usize) -> creso_extensions::editors::Effect {
    use creso_extensions::editors::{CanvasUpdate, Effect, Overlay, Region, Tone};
    let grow = f32::from(u16::try_from(step).unwrap_or(u16::MAX)) * 4.0;
    let region = Region {
        page: 0,
        x: 100.0,
        y: 100.0,
        width: 200.0 + grow,
        height: 150.0 + grow,
    };
    let overlays = vec![
        Overlay::Rect {
            region,
            tone: Tone::Accent,
            filled: false,
        },
        Overlay::Label {
            page: 0,
            x: 100.0,
            y: 80.0,
            text: format!("{} × {}", 200.0 + grow, 150.0 + grow),
            tone: Tone::Accent,
        },
    ];
    Effect::new().with_canvas(CanvasUpdate::new().with_overlays(overlays))
}

/// Scrolls the editor down one step per frame.
fn scroll_editor(cx: &mut TestAppContext, window: creso_kit::AnyWindowHandle) {
    let mut window_cx = VisualTestContext::from_window(window, cx);
    for _ in 0..STEPS {
        window_cx.simulate_event(swipe(point(px(500.0), px(300.0)), 40.0));
    }
}

/// Types one character per frame into the focused editor.
fn type_characters(cx: &mut TestAppContext, window: creso_kit::AnyWindowHandle) {
    for _ in 0..STEPS {
        cx.simulate_input(window, "a");
        cx.run_until_parked();
    }
}
