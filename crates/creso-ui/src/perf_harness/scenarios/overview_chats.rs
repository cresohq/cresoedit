//! What one can do with the chats and projects in the overview without opening them.

use std::path::{Path, PathBuf};

use creso_kit::{
    Action, Bounds, Modifiers, MouseButton, Pixels, TestAppContext, VisualTestContext,
};
use creso_ui_agents::chats;

use super::super::fixture::{Harness, OpenFile};
use super::project_focus::{add_named_projects, add_projects, open_overview, origin, shown};
use crate::actions::{ArchiveAgentChat, RenameAgentChat, ToggleAgentChatMark};
use crate::app_state;
use crate::modals::ActiveModal;

/// A window with its own project, and the chats of another one in the overview.
struct Listed {
    harness: Harness,
    own: PathBuf,
    other: PathBuf,
    /// The chats added to the other project. Scenarios before this one may have left more.
    chats: Vec<String>,
}

fn list_chats_of_another_project(scenario: &str, cx: &mut TestAppContext) -> Listed {
    let harness = Harness::boot(scenario, OpenFile::Main, cx);
    let other = add_named_projects(&harness, "chats", 1, cx)
        .first()
        .cloned();
    let other = other.unwrap_or_default();
    let (own, ..) = shown(&harness, cx);
    harness.update_workspace(cx, |ws, window, cx| ws.focus_project(&other, window, cx));
    let earlier = open_chats(&other, cx);
    harness.update_workspace(cx, |ws, _, cx| {
        ws.agent_panel.update(cx, |panel, cx| {
            assert!(panel.add_idle_chats_for_perf(3, cx));
            // Empty chats go with their project.
            panel.add_replies_to_chats_for_perf(1, cx);
        });
    });
    open_overview(&harness, cx);
    harness.update_workspace(cx, |ws, window, cx| ws.focus_project(&own, window, cx));
    open_overview(&harness, cx);
    if open_chats(&other, cx).is_empty() || !is_listed(&harness, &other, cx) {
        harness.click(cx, "overview-project-chats-000");
    }
    let mut chats = open_chats(&other, cx);
    chats.retain(|chat| !earlier.contains(chat));
    assert_eq!(chats.len(), 3);
    assert!(is_listed(&harness, &other, cx), "the chats have rows");
    assert_eq!(shown(&harness, cx).0, own);
    Listed {
        harness,
        own,
        other,
        chats,
    }
}

impl Listed {
    /// Which of its chats are still open.
    fn open(&self, cx: &TestAppContext) -> Vec<bool> {
        let open = open_chats(&self.other, cx);
        self.chats.iter().map(|chat| open.contains(chat)).collect()
    }
}

fn open_chats(project: &Path, cx: &TestAppContext) -> Vec<String> {
    cx.read(|cx| {
        let project = chats::project(project, cx);
        project.map_or_default(|project| {
            let chats = project.chats.iter();
            chats.map(|chat| chat.chat_id.clone()).collect()
        })
    })
}

fn is_listed(harness: &Harness, project: &Path, cx: &TestAppContext) -> bool {
    let chats = open_chats(project, cx);
    !chats.is_empty() && chats.iter().all(|chat| row(harness, chat, cx).is_some())
}

/// `debug_bounds` takes a `'static` selector; a few bytes per chat in a test.
fn selector(part: &str, chat: &str) -> &'static str {
    format!("overview-{part}-{chat}").leak()
}

fn row(harness: &Harness, chat: &str, cx: &TestAppContext) -> Option<Bounds<Pixels>> {
    bounds(harness, selector("chat", chat), cx)
}

fn bounds(harness: &Harness, row: &'static str, cx: &TestAppContext) -> Option<Bounds<Pixels>> {
    let mut view = VisualTestContext::from_window(harness.window, cx);
    view.update(|window, _| window.refresh());
    view.run_until_parked();
    view.debug_bounds(row)
}

fn right_click(harness: &Harness, row: &'static str, cx: &TestAppContext) {
    let over = bounds(harness, row, cx).unwrap_or_default().center();
    let mut view = VisualTestContext::from_window(harness.window, cx);
    view.simulate_mouse_down(over, MouseButton::Right, Modifiers::default());
    view.simulate_mouse_up(over, MouseButton::Right, Modifiers::default());
    view.run_until_parked();
}

/// Chooses item `index` of the open menu of a chat, which runs `action`.
fn choose(harness: &Harness, index: usize, action: impl Action, cx: &mut TestAppContext) {
    if cfg!(any(target_os = "macos", target_os = "windows")) {
        // The system draws the menu, and the focus stays in the window.
        cx.dispatch_action(harness.window, action);
    } else {
        // The menu is part of the window and has the focus until an item is chosen.
        let keys = format!("{}enter", "down ".repeat(index + 1));
        cx.simulate_keystrokes(harness.window, &keys);
    }
    cx.run_until_parked();
}

fn title_and_mark(project: &Path, chat: &str, cx: &TestAppContext) -> Option<(String, bool)> {
    cx.read(|cx| {
        let chat = chats::chat_by_id(project, chat, cx)?;
        Some((chat.title.clone(), chat.marked))
    })
}

/// The menu of a chat changes that chat, and the window stays with its own project.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_chat_of_another_project_has_its_menu(cx: &mut TestAppContext) {
    let list = list_chats_of_another_project("overview_chat_menu", cx);
    let (harness, other) = (&list.harness, &list.other);
    let Some([first, second, third]) = list.chats.first_chunk::<3>() else {
        return;
    };
    let own_chats = open_chats(&list.own, cx);

    right_click(harness, selector("chat", second), cx);
    choose(harness, 1, ToggleAgentChatMark, cx);
    let marks = [first, second, third]
        .map(|chat| title_and_mark(other, chat, cx).is_some_and(|(_, marked)| marked));
    assert_eq!(marks, [false, true, false]);

    right_click(harness, selector("chat", third), cx);
    choose(harness, 0, RenameAgentChat, cx);
    harness.update_workspace(cx, |ws, window, cx| {
        if let Some(ActiveModal::RenameAgentChat { input, .. }) = &ws.modal.active {
            let input = input.clone();
            input.update(cx, |input, cx| input.set_value("Another name", window, cx));
        }
        ws.with_chat(cx, |chat, cx| chat.submit_rename_agent_chat(window, cx));
    });
    let title = title_and_mark(other, third, cx).map(|(title, _)| title);
    assert_eq!(title.as_deref(), Some("Another name"));

    right_click(harness, selector("chat", first), cx);
    choose(harness, 2, ArchiveAgentChat, cx);
    assert_eq!(list.open(cx), [false, true, true]);
    assert!(row(harness, first, cx).is_none());

    assert_eq!(shown(harness, cx).0, list.own);
    assert_eq!(open_chats(&list.own, cx), own_chats);
}

/// The button shows under the mouse and archives only its chat, without opening it.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_chat_is_archived_from_its_row(cx: &mut TestAppContext) {
    let list = list_chats_of_another_project("overview_chat_archive", cx);
    let second = list.chats.get(1).map_or("", String::as_str);
    let button = selector("archive", second);
    assert!(
        origin(&list.harness, button, cx).is_none(),
        "shown without a mouse"
    );
    let over = row(&list.harness, second, cx).unwrap_or_default().center();
    let mut view = VisualTestContext::from_window(list.harness.window, cx);
    view.simulate_mouse_move(over, None, Modifiers::default());
    view.run_until_parked();
    list.harness.click(cx, button);
    assert_eq!(list.open(cx), [true, false, true]);
    assert_eq!(shown(&list.harness, cx).0, list.own);
}

/// A right click on a project opens the menu of its button where the mouse is.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_right_click_opens_the_menu_of_a_project(cx: &mut TestAppContext) {
    let harness = Harness::boot("overview_project_menu", OpenFile::Main, cx);
    let other = add_projects(&harness, 1, cx).first().cloned();
    open_overview(&harness, cx);
    let project = "overview-project-other-000";
    let is_open = |cx: &TestAppContext| {
        harness.read_workspace(cx, |ws, cx| {
            ws.navigation.overview.read(cx).has_context_menu()
        })
    };
    right_click(&harness, project, cx);
    assert!(is_open(cx));
    cx.simulate_keystrokes(harness.window, "escape");
    cx.run_until_parked();
    assert!(!is_open(cx));
    assert!(shown(&harness, cx).2, "only the menu is closed");

    right_click(&harness, project, cx);
    // Open in a new window, pin, set aside.
    cx.simulate_keystrokes(harness.window, "down down down enter");
    cx.run_until_parked();
    let entry = cx.read(|cx| {
        app_state::project_store(cx)
            .get(&other.unwrap_or_default())
            .cloned()
    });
    assert!(entry.is_some_and(|entry| entry.set_aside));
    assert!(!is_open(cx));

    // The focus is back in the search, where the same key leads back to the project.
    cx.simulate_keystrokes(harness.window, "escape");
    cx.run_until_parked();
    assert!(!shown(&harness, cx).2);
}

/// A reply goes on being read while the window shows another project, and its chat says so.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_chat_that_is_read_aloud_has_a_speaker(cx: &mut TestAppContext) {
    let list = list_chats_of_another_project("overview_chat_speaker", cx);
    let speakers = |cx: &TestAppContext| -> Vec<bool> {
        let chats = list.chats.iter();
        chats
            .map(|chat| origin(&list.harness, selector("speaker", chat), cx).is_some())
            .collect()
    };
    let read = |chat: Option<&str>, cx: &TestAppContext| {
        list.harness.update_workspace(cx, |ws, _, cx| {
            ws.agent_panel
                .update(cx, |panel, cx| panel.read_aloud_for_perf(chat, cx));
        });
    };
    assert_eq!(speakers(cx), [false; 3]);
    read(list.chats.get(1).map(String::as_str), cx);
    assert_eq!(speakers(cx), [false, true, false]);
    read(None, cx);
    assert_eq!(speakers(cx), [false; 3]);
}

/// The chat list of a single project has the speaker too.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_chat_list_of_a_project_has_the_speaker(cx: &mut TestAppContext) {
    let harness = Harness::boot("rail_chat_speaker", OpenFile::Main, cx);
    let (own, ..) = shown(&harness, cx);
    harness.update_workspace(cx, |ws, _, cx| {
        ws.agent_panel.update(cx, |panel, cx| {
            assert!(panel.add_idle_chats_for_perf(2, cx));
        });
    });
    cx.simulate_keystrokes(harness.window, "secondary-i");
    cx.run_until_parked();
    let chats = open_chats(&own, cx);
    let speakers = |cx: &TestAppContext| -> Vec<bool> {
        let rows = chats.iter().map(|chat| {
            let speaker = format!("ai-full-rail-speaker-{chat}").leak();
            origin(&harness, speaker, cx).is_some()
        });
        rows.collect()
    };
    assert_eq!(speakers(cx), [false; 2]);
    harness.update_workspace(cx, |ws, _, cx| {
        ws.agent_panel.update(cx, |panel, cx| {
            panel.read_aloud_for_perf(chats.last().map(String::as_str), cx);
        });
    });
    assert_eq!(speakers(cx), [false, true]);
}
