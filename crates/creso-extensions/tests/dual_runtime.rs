//! A package with a command, a custom editor and a view in one executable
//! (`tests/support/fake_dual.rs`, `extension::run_or_serve`), started both ways.
#![cfg(unix)]

#[path = "support/extraction.rs"]
mod extraction;

use std::error::Error;
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::sync::Arc;

use creso_extension_api::extension::{Effect, Envelope, Event};
use creso_extension_api::ui::{Topic, ViewModel};
use creso_extensions::editors::{EditorContribution, ExtensionEditors, Surface};
use creso_extensions::session::{SessionProgram, SessionRegistry};
use creso_extensions::views::{LiveViews, ViewContribution, ViewKind};

type TestResult = Result<(), Box<dyn Error>>;

const EXECUTABLE: &str = env!("CARGO_BIN_EXE_creso-fake-dual-extension");

/// The host's way to run a command: the envelope on stdin, end of input, read stdout.
fn run_command(input: &[u8]) -> Result<Envelope<Effect>, Box<dyn Error>> {
    let mut child = Command::new(EXECUTABLE)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    child.stdin.take().ok_or("no stdin")?.write_all(input)?;
    let output = child.wait_with_output()?;
    assert!(output.status.success(), "{:?}", output.status);
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn shout() -> Event {
    Event::Command {
        id: "shout".into(),
        selection: None,
        target: None,
        item: None,
        file: None,
    }
}

#[test]
fn a_command_envelope_runs_the_command() -> TestResult {
    let compact = serde_json::to_vec(&Envelope::new(shout()))?;
    let reply = run_command(&compact)?;
    assert!(matches!(reply.payload, Effect::Message { ref text } if text == "command"));

    // A pretty-printed envelope starts with `{` on its own line and is still a command.
    let pretty = serde_json::to_vec_pretty(&Envelope::new(shout()))?;
    let reply = run_command(&pretty)?;
    assert!(matches!(reply.payload, Effect::Message { ref text } if text == "command"));
    Ok(())
}

#[test]
fn an_incompatible_command_envelope_fails() -> TestResult {
    let mut child = Command::new(EXECUTABLE)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let request = br#"{"api_version":999,"payload":{"type":"command","id":"shout"}}"#;
    child.stdin.take().ok_or("no stdin")?.write_all(request)?;
    assert!(!child.wait_with_output()?.status.success());
    Ok(())
}

#[test]
fn hello_starts_a_session_for_the_editor_and_the_view() -> TestResult {
    extraction::isolate()?;
    let bytes = std::fs::read(EXECUTABLE)?;
    let program = SessionProgram::from_binary(bytes);
    let registry = Arc::new(SessionRegistry::default());

    let editors = ExtensionEditors::new(
        1,
        "test.dual",
        program.clone(),
        &[EditorContribution {
            id: "grid".into(),
            title: "Grid".into(),
            extensions: vec!["grid".into()],
            binary: false,
            text_buffer: false,
            default: true,
            surface: Surface::Grid,
        }],
        Arc::clone(&registry),
    );
    let (document, layout) = editors.open("grid", "a.grid")?;
    assert_eq!(layout.rows, 3);
    let rows = document.rows(1, 5)?;
    assert_eq!(rows.rows.len(), 2);

    let views = LiveViews::new(
        1,
        "test.dual",
        program,
        &[ViewContribution {
            id: "mode".into(),
            kind: ViewKind::Status,
            title: "Mode".into(),
            when: Vec::new(),
        }],
        &[Topic::Project],
        Arc::clone(&registry),
    )?;
    views.set_visible("mode", true);
    assert_eq!(
        views.render("mode")?,
        ViewModel::Status {
            label: "session".into(),
            tooltip: None
        }
    );
    Ok(())
}
