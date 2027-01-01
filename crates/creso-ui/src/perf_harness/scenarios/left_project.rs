//! What belongs to a project stays with it when the window leaves: drafts, dictations, messages that
//! could not be sent, and tabs that were still opening.

use std::path::{Path, PathBuf};

use creso_chats_client::computers::ComputerState;
use creso_core::launch::ChatLink;
use creso_core::{FolderMove, WindowSession};
use creso_kit::TestAppContext;
use creso_kit::component::speech::SpeechEvent;
use creso_ui_chat::AgentPanelView;

use super::super::fixture::{Harness, OpenFile};
use super::computers::{away, enlist, focus};
use super::project_focus::{open_overview, shown};
use super::project_switch::other_project;
use crate::app_state;
use crate::launch::chat::try_show;
use crate::workspace::{CresoWorkspace, folder_move};

/// A window with a chat in its project, and one more project.
fn boot(scenario: &str, cx: &TestAppContext) -> (Harness, PathBuf, PathBuf) {
    let harness = Harness::boot(scenario, OpenFile::MainAndLong, cx);
    // A folder of its own: the chats here are saved, and other scenarios count draws without any.
    let (first, other) = other_project(&harness, &format!("{scenario}_other"), cx);
    add_chats(&harness, cx);
    (harness, first, other)
}

fn add_chats(harness: &Harness, cx: &TestAppContext) {
    harness.update_workspace(cx, |ws, _, cx| {
        ws.agent_panel.update(cx, |panel, cx| {
            assert!(panel.add_idle_chats_for_perf(2, cx));
            panel.add_replies_to_chats_for_perf(1, cx);
        });
    });
    cx.run_until_parked();
}

fn write(ws: &CresoWorkspace, text: &str, window: &mut creso_kit::Window, cx: &mut creso_kit::App) {
    let input = ws.chat().agent_state(cx).prompt_input.clone();
    input.update(cx, |input, cx| input.set_value(text.to_owned(), window, cx));
}

fn draft_in(ws: &CresoWorkspace, cx: &creso_kit::App) -> String {
    let input = &ws.chat().agent_state(cx).prompt_input;
    input.read(cx).value().to_string()
}

fn draft(harness: &Harness, cx: &TestAppContext) -> String {
    harness.read_workspace(cx, draft_in)
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
#[expect(clippy::disallowed_methods, reason = "test: renames a folder")]
fn a_draft_and_the_chat_stay_when_the_folder_is_renamed(cx: &TestAppContext) {
    let (harness, first, other) = boot("left_renamed", cx);
    let chat = |cx: &TestAppContext| {
        harness.read_workspace(cx, |ws, cx| {
            ws.chat().agent_state(cx).active_chat_id.clone()
        })
    };
    let before = chat(cx);
    assert!(before.is_some());
    harness.update_workspace(cx, |ws, window, cx| write(ws, "For here", window, cx));
    focus(&harness, &other, cx);
    assert_eq!(draft(&harness, cx), "");
    harness.update_workspace(cx, |ws, window, cx| write(ws, "For there", window, cx));

    let (moved_to, moved_first) = (
        other.with_file_name("left_renamed_moved"),
        first.with_file_name("left_renamed_first"),
    );
    // One is shown, the other was left.
    for (from, to) in [(&other, &moved_to), (&first, &moved_first)] {
        harness.update_workspace(cx, |ws, window, cx| {
            folder_move::suspend_project(ws, cx);
            let renamed = std::fs::rename(from, to);
            assert!(renamed.is_ok(), "{renamed:?}");
            let moved = FolderMove::new(from, to);
            folder_move::follow_folder_move(ws, &moved, window, cx);
            app_state::follow_folder_move(&moved, cx);
            folder_move::resume_project(ws, &moved_to, window, cx);
        });
        cx.run_until_parked();
        assert_eq!(draft(&harness, cx), "For there");
    }
    focus(&harness, &moved_first, cx);
    assert_eq!(draft(&harness, cx), "For here");
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_dictation_ends_in_the_draft_it_was_for(cx: &TestAppContext) {
    let (harness, first, other) = boot("left_dictation", cx);
    harness.update_workspace(cx, |ws, window, cx| write(ws, "Before.", window, cx));
    focus(&harness, &other, cx);
    let speak = |text: &'static str| {
        harness.update_workspace(cx, |ws, _, cx| {
            let speech = ws.chat().agent_state(cx).speech_state.clone();
            speech.update(cx, |_, cx| cx.emit(SpeechEvent::Final(text.into())));
        });
        cx.run_until_parked();
    };
    harness.update_workspace(cx, |ws, _, cx| {
        ws.with_chat(cx, |chat, cx| chat.dictate_for_perf(&first, cx));
    });
    speak("Spoken.");
    assert_eq!(draft(&harness, cx), "");
    // The next one is for this project.
    speak("Here.");
    assert_eq!(draft(&harness, cx), "Here.");
    focus(&harness, &first, cx);
    assert_eq!(draft(&harness, cx), "Before. Spoken.");
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_message_that_was_not_sent_waits_in_its_chat(cx: &TestAppContext) {
    let (harness, first, other) = boot("left_not_sent", cx);
    let chat = harness.read_workspace(cx, |ws, cx| {
        let id = ws.chat().agent_state(cx).active_chat_id.clone();
        Some((ws.chat().active_agent_session_id(cx)?, id?))
    });
    let Some((key, id)) = chat else {
        assert!(chat.is_some(), "no chat is shown");
        return;
    };
    focus(&harness, &other, cx);
    add_chats(&harness, cx);
    harness.update_workspace(cx, |ws, window, cx| {
        ws.with_chat(cx, |chat, cx| {
            chat.refuse_prompt_for_perf(&first, (key, &id), "Lost?", window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(draft(&harness, cx), "", "another agent would get it");
    focus(&harness, &first, cx);
    assert_eq!(draft(&harness, cx), "Lost?");
}

/// Begins to open `project`, without waiting for it as `focus` does.
fn begin(project: &Path, cx: &TestAppContext) {
    cx.update(|cx| {
        for window in app_state::open_windows(cx) {
            window.update(cx, |ws, window, cx| ws.focus_project(project, window, cx));
        }
    });
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn tabs_that_were_still_opening_stay_saved(cx: &TestAppContext) {
    let (harness, first, other) = boot("left_loading", cx);
    enlist(ComputerState::Connecting, cx);
    let tabs = harness.read_workspace(cx, |ws, _| ws.open_file_paths());
    assert_eq!(tabs.len(), 2);
    focus(&harness, &other, cx);
    begin(&first, cx);
    // One step at a time, until the project is here and its tabs are not.
    let is_loading = |cx: &TestAppContext| {
        harness.read_workspace(cx, |ws, _| {
            ws.shown_project() == Some(&*first) && ws.open_file_paths().is_empty()
        })
    };
    while !is_loading(cx) && cx.executor().tick() {}
    assert!(is_loading(cx), "the tabs opened with the project");
    // Another computer shows at once.
    focus(&harness, &away(), cx);
    assert_eq!(
        harness.read_workspace(cx, |ws, _| ws.open_file_paths()),
        [PathBuf::new(); 0]
    );
    focus(&harness, &first, cx);
    assert_eq!(
        harness.read_workspace(cx, |ws, _| ws.open_file_paths()),
        tabs
    );
}

/// The dialog of an SSH project is about the last choice: the one before must not open behind it.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_choice_that_asks_first_replaces_the_one_before(cx: &TestAppContext) {
    let (harness, first, other) = boot("left_asks", cx);
    harness.update_workspace(cx, |ws, window, cx| {
        ws.focus_project(&other, window, cx);
        ws.focus_project(Path::new("ssh://devbox/srv/app"), window, cx);
    });
    cx.run_until_parked();
    harness.read_workspace(cx, |ws, _| assert!(ws.modal.active.is_some()));
    assert_eq!(shown(&harness, cx).0, first);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_archive_shows_instead_of_the_overview(cx: &mut TestAppContext) {
    let (harness, ..) = boot("left_archive", cx);
    cx.simulate_keystrokes(harness.window, "secondary-i secondary-shift-p");
    cx.run_until_parked();
    let (_, agent, overview, _) = shown(&harness, cx);
    assert!(agent && overview);
    harness.update_workspace(cx, |ws, _, cx| ws.open_chat_archive(cx));
    let (_, agent, overview, _) = shown(&harness, cx);
    assert!(agent && !overview);
}

/// Creso Pilot of the other computer must not stay in front of a local project.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn areas_do_not_follow_to_another_computer_or_back(cx: &TestAppContext) {
    let (harness, first, _) = boot("left_areas", cx);
    enlist(ComputerState::Connecting, cx);
    let pilot = |cx: &TestAppContext| {
        harness.read_workspace(cx, |ws, cx| ws.agent_panel.read(cx).shows_pilot())
    };
    for next in [away(), first] {
        harness.update_workspace(cx, |ws, window, cx| {
            ws.with_chat(cx, |chat, cx| chat.open_pilot_view(window, cx));
        });
        cx.run_until_parked();
        assert!(pilot(cx), "before {}", next.display());
        focus(&harness, &next, cx);
        assert!(!pilot(cx), "in {}", next.display());
    }
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_draft_for_another_computer_stays_there_after_a_restart(cx: &TestAppContext) {
    let (_harness, first, _) = boot("left_restart", cx);
    enlist(ComputerState::Connecting, cx);
    let session = WindowSession {
        project_path: Some(away()),
        ..WindowSession::default()
    };
    cx.update(|cx| app_state::open_editor_window(Some(session), true, cx).detach());
    cx.run_until_parked();
    let window = cx.update(|cx| {
        app_state::open_windows(cx).into_iter().find(|window| {
            let ws = window.workspace.upgrade();
            ws.is_some_and(|ws| ws.read(cx).is_away())
        })
    });
    let Some(window) = window else {
        assert!(window.is_some(), "no window on the other computer");
        return;
    };
    for (project, written, expected) in [
        (None, "For there", "For there"),
        (Some(&first), "", ""),
        (Some(&away()), "", "For there"),
    ] {
        cx.update(|cx| {
            window.update(cx, |ws, window, cx| {
                if let Some(project) = project {
                    ws.focus_project(project, window, cx);
                } else {
                    write(ws, written, window, cx);
                }
            });
        });
        cx.run_until_parked();
        let workspace = window.workspace.upgrade();
        let text = workspace.map(|ws| cx.read(|cx| draft_in(ws.read(cx), cx)));
        assert_eq!(text.as_deref(), Some(expected), "{project:?}");
    }
}

/// A list of another window may know the chat before this window shows its project.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_notification_waits_for_the_project_of_its_chat(cx: &mut TestAppContext) {
    let (harness, first, other) = boot("left_notification", cx);
    let chats = harness.read_workspace(cx, |ws, cx| {
        let chats = ws.chat().agent_runtime(cx).map(|project| {
            let chats = project.chats.iter();
            chats.map(|chat| chat.chat_id.clone()).collect::<Vec<_>>()
        });
        chats.unwrap_or_default()
    });
    assert_eq!(chats.len(), 2);
    // The chats stay known, because the overview lists them.
    open_overview(&harness, cx);
    for chat_id in chats {
        focus(&harness, &other, cx);
        open_overview(&harness, cx);
        begin(&first, cx);
        let link = ChatLink {
            project: first.clone(),
            chat_id: chat_id.clone(),
        };
        while !cx.update(|cx| try_show(&link, cx)) && cx.executor().tick() {}
        cx.run_until_parked();
        harness.read_workspace(cx, |ws, cx| {
            let panel: &AgentPanelView = ws.agent_panel.read(cx);
            assert!(panel.is_attached_to(&first));
            let active = ws.chat().agent_state(cx).active_chat_id.clone();
            assert_eq!(active.as_deref(), Some(&*chat_id));
        });
    }
}
