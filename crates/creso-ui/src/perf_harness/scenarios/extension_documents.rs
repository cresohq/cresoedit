//! A document of an extension that is open in two windows: a save in one updates the other.
//! Checks state, not render counts.
//!
//! The provider is a script that keeps one note and refuses a save based on an old revision, like
//! Joplin does.
#![expect(
    clippy::panic,
    clippy::disallowed_methods,
    reason = "test scenario: writes the provider and reads the note back"
)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use creso_core::DocumentId;
use creso_kit::{AnyWindowHandle, TestAppContext};

use super::super::fixture::{Harness, OpenFile, sandbox_home};
use crate::workspace::extensions::saved_document_hooks as hooks;

const MANIFEST: &str = r#"id = "notes"
name = "Notes"
api_version = 1
executable = "provider"
"#;

const PROVIDER: &str = r#"#!/usr/bin/env python3
import hashlib, json, sys

def read():
    with open("note.md", newline="") as file:
        return file.read()

def revision():
    return hashlib.sha256(read().encode()).hexdigest()

action = json.load(sys.stdin)["action"]
if action["type"] == "list":
    answer = {"type": "list", "items": [{"id": "note", "label": "Note", "kind": "document"}]}
elif action["type"] == "open":
    answer = {"type": "document", "title": "Note", "language": "md", "text": read(),
              "revision": revision()}
elif action["revision"] != revision():
    answer = {"type": "error", "message": "The note changed"}
else:
    with open("note.md", "w", newline="") as file:
        file.write(action["text"])
    answer = {"type": "saved", "revision": revision()}
json.dump(answer, sys.stdout)
"#;

/// Two windows that show the same note.
struct Windows {
    harness: Harness,
    first: AnyWindowHandle,
    second: AnyWindowHandle,
    folder: PathBuf,
}

impl Drop for Windows {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Windows {
    fn boot(scenario: &str, note: &str, cx: &TestAppContext) -> Self {
        let harness = Harness::boot_with(
            scenario,
            OpenFile::Main,
            |config| config.autosave = false,
            cx,
        );
        let folder = install_provider(note);
        let first = harness.window;
        cx.update(crate::app_state::open_new_empty_window);
        cx.run_until_parked();
        let second = cx.windows().into_iter().find(|window| *window != first);
        let Some(second) = second else {
            panic!("no second window opened");
        };
        let mut windows = Self {
            harness,
            first,
            second,
            folder,
        };
        for window in [first, second] {
            windows.show(window).update_workspace(cx, |ws, window, cx| {
                hooks::reload(ws, window, cx);
            });
            windows.show(window).update_workspace(cx, |ws, window, cx| {
                hooks::open_panel(ws, "notes", window, cx);
            });
            windows.show(window).update_workspace(cx, |ws, window, cx| {
                hooks::open_item(ws, "note", window, cx);
            });
            assert_eq!(windows.text(window, cx), note.replace("\r\n", "\n"));
        }
        windows
    }

    fn show(&mut self, window: AnyWindowHandle) -> &Harness {
        self.harness.window = window;
        &self.harness
    }

    fn note(&mut self, window: AnyWindowHandle, cx: &TestAppContext) -> DocumentId {
        self.show(window)
            .read_workspace(cx, |ws, _| ws.active_focused_doc_id())
            .unwrap_or_else(|| panic!("the window shows no note"))
    }

    fn text(&mut self, window: AnyWindowHandle, cx: &TestAppContext) -> String {
        self.show(window).focused_text(cx)
    }

    fn revision(&mut self, window: AnyWindowHandle, cx: &TestAppContext) -> Option<String> {
        let id = self.note(window, cx);
        self.show(window)
            .read_workspace(cx, |ws, _| hooks::revision(ws, id).map(ToOwned::to_owned))
    }

    fn is_dirty(&mut self, window: AnyWindowHandle, cx: &TestAppContext) -> bool {
        let id = self.note(window, cx);
        self.show(window).read_workspace(cx, |ws, _| {
            ws.tabs
                .document(id)
                .is_some_and(creso_core::Document::is_dirty)
        })
    }

    fn notice(&mut self, window: AnyWindowHandle, cx: &TestAppContext) -> String {
        self.show(window)
            .read_workspace(cx, |ws, _| hooks::notice(ws).unwrap_or_default().to_owned())
    }

    fn type_text(&mut self, window: AnyWindowHandle, text: &str, cx: &mut TestAppContext) {
        self.show(window).focus_editor(cx);
        cx.simulate_input(window, text);
        cx.run_until_parked();
    }

    fn save(&mut self, window: AnyWindowHandle, cx: &TestAppContext) {
        let id = self.note(window, cx);
        self.show(window).update_workspace(cx, |ws, window, cx| {
            hooks::save(ws, id, window, cx);
        });
    }

    fn stored(&self) -> String {
        std::fs::read_to_string(self.folder.join("note.md")).unwrap_or_default()
    }
}

fn install_provider(note: &str) -> PathBuf {
    let Some(config) = creso_core::paths::config_base() else {
        panic!("the sandbox has no config folder");
    };
    assert!(config.starts_with(sandbox_home()));
    let folder = config.join("cresoedit/extensions/notes");
    let provider = folder.join("provider");
    let installed = std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(folder.join("extension.toml"), MANIFEST))
        .and_then(|()| std::fs::write(folder.join("note.md"), note))
        .and_then(|()| std::fs::write(&provider, PROVIDER))
        .and_then(|()| std::fs::set_permissions(&provider, std::fs::Permissions::from_mode(0o755)));
    assert!(installed.is_ok(), "{installed:?}");
    folder
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_save_updates_the_clean_tab_of_the_other_window(cx: &mut TestAppContext) {
    let mut windows = Windows::boot("extension_documents", "one\r\ntwo\r\nthree\r\n", cx);
    let (first, second) = (windows.first, windows.second);
    windows
        .show(second)
        .update_focused_editor(cx, |editor, _, cx| {
            editor.set_selected_range_with_direction(5..7, false, cx);
        });

    windows.type_text(first, "ab ", cx);
    assert!(windows.is_dirty(first, cx));
    windows.save(first, cx);
    assert_eq!(windows.stored(), "ab one\r\ntwo\r\nthree\r\n");
    assert_eq!(windows.text(second, cx), "ab one\ntwo\nthree\n");
    assert!(!windows.is_dirty(first, cx) && !windows.is_dirty(second, cx));
    assert_eq!(windows.revision(first, cx), windows.revision(second, cx));
    // Still "wo" in the second line.
    windows
        .show(second)
        .update_focused_editor(cx, |editor, _, _| {
            assert_eq!(editor.selected_range(), 8..10);
        });

    // The second window saves on top of it, and the first one follows.
    windows.type_text(second, "OW", cx);
    windows.save(second, cx);
    assert_eq!(windows.notice(second, cx), "Saved: Note");
    assert_eq!(windows.stored(), "ab one\r\ntOW\r\nthree\r\n");
    assert_eq!(windows.text(first, cx), "ab one\ntOW\nthree\n");
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn unsaved_edits_of_the_other_window_stay_and_cannot_overwrite(cx: &mut TestAppContext) {
    let mut windows = Windows::boot("extension_documents_dirty", "text\n", cx);
    let (first, second) = (windows.first, windows.second);
    windows.type_text(second, "mine ", cx);
    let before = windows.revision(second, cx);
    windows.type_text(first, "theirs ", cx);
    windows.save(first, cx);
    assert_eq!(windows.stored(), "theirs text\n");
    assert_eq!(windows.text(second, cx), "mine text\n");
    assert_eq!(windows.revision(second, cx), before);

    windows.save(second, cx);
    assert_eq!(windows.notice(second, cx), "Save failed: The note changed");
    assert_eq!(windows.stored(), "theirs text\n");
    assert_eq!(windows.text(second, cx), "mine text\n");
    assert_eq!(windows.text(first, cx), "theirs text\n");
}

/// Text typed while the save runs stays in the saving window. Closing its tab in that moment does
/// not keep the save from the other window.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_other_window_gets_exactly_the_saved_text(cx: &mut TestAppContext) {
    let mut windows = Windows::boot("extension_documents_in_flight", "text\n", cx);
    let (first, second) = (windows.first, windows.second);
    let id = windows.note(first, cx);
    windows.type_text(first, "saved ", cx);
    windows.show(first).update_workspace(cx, |ws, window, cx| {
        hooks::save(ws, id, window, cx);
        let editor = ws.editors.get(&id).map(|slot| slot.state.clone());
        let Some(editor) = editor else {
            panic!("the note has no editor");
        };
        editor.update(cx, |editor, cx| editor.insert("newer ", window, cx));
    });
    assert_eq!(windows.stored(), "saved text\n");
    assert_eq!(windows.text(first, cx), "saved newer text\n");
    assert!(windows.is_dirty(first, cx));
    assert_eq!(windows.text(second, cx), "saved text\n");
    assert!(!windows.is_dirty(second, cx));

    windows.show(first).update_workspace(cx, |ws, window, cx| {
        hooks::save(ws, id, window, cx);
        hooks::discard(ws, id, window, cx);
    });
    assert_eq!(windows.stored(), "saved newer text\n");
    assert_eq!(windows.text(second, cx), "saved newer text\n");
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_markdown_preview_in_the_other_window_follows(cx: &mut TestAppContext) {
    let mut windows = Windows::boot("extension_documents_preview", "text\n", cx);
    let (first, second) = (windows.first, windows.second);
    let id = windows.note(second, cx);
    let previewed = |windows: &mut Windows, cx: &TestAppContext| {
        let shown = windows
            .show(second)
            .read_workspace(cx, |ws, cx| hooks::previewed_text(ws, id, cx));
        shown.map(|text| text.trim().to_owned())
    };
    windows.show(second).update_workspace(cx, |ws, window, cx| {
        hooks::open_preview(ws, id, window, cx);
    });
    assert_eq!(previewed(&mut windows, cx).as_deref(), Some("text"));

    windows.type_text(first, "new ", cx);
    windows.save(first, cx);
    assert_eq!(previewed(&mut windows, cx).as_deref(), Some("new text"));
}
