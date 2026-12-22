//! A package whose command, custom editor and view share one session
//! (`tests/support/fake_package.rs`).
#![cfg(unix)]

#[path = "support/extraction.rs"]
mod extraction;

use std::error::Error;
use std::sync::Arc;
use std::time::Duration;

use creso_extension_api::extension::{EVENT_CAPABILITY, Effect, Event};
use creso_extension_api::ui::{Topic, ViewModel};
use creso_extensions::ExtensionError;
use creso_extensions::editors::{EditorContribution, ExtensionEditors, Surface};
use creso_extensions::session::{CallOptions, SessionKey, SessionProgram, SessionRegistry};
use creso_extensions::views::{LiveViews, ViewContribution, ViewKind};

type TestResult = Result<(), Box<dyn Error>>;

const EXECUTABLE: &str = env!("CARGO_BIN_EXE_creso-fake-package-extension");

#[test]
fn every_part_of_a_package_shares_one_process_and_its_state() -> TestResult {
    extraction::isolate()?;
    let bytes = std::fs::read(EXECUTABLE)?;
    let program = SessionProgram::from_binary(bytes);
    let registry = Arc::new(SessionRegistry::default());

    let editors = ExtensionEditors::new(
        1,
        "test.package",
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
        "test.package",
        program.clone(),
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
    let label = |shouts: usize| ViewModel::Status {
        label: format!("{shouts} shouts"),
        tooltip: None,
    };
    assert_eq!(views.render("mode")?, label(0));
    assert_eq!(registry.running(), 1);

    // The command changes what the view shows.
    let key = SessionKey::package(1, "test.package");
    assert!(key.is_package());
    let shout = || -> Result<Effect, Box<dyn Error>> {
        let session = registry.package(&key, &program, EVENT_CAPABILITY)?;
        let event = serde_json::to_value(Event::command("shout"))?;
        let options = CallOptions::within(Duration::from_secs(10));
        Ok(session.call(EVENT_CAPABILITY, event, options)?.wait_as()?)
    };
    assert_eq!(shout()?, Effect::Message { text: "HEY".into() });
    assert_eq!(views.render("mode")?, label(1));

    // Hiding the view or closing the tab leaves the process to the other one.
    views.set_visible("mode", false);
    assert_eq!(registry.running(), 1);
    assert_eq!(document.rows(0, 1)?.rows.len(), 1);
    views.set_visible("mode", true);
    assert_eq!(views.render("mode")?, label(1));
    drop(document);
    assert_eq!(views.render("mode")?, label(1));
    views.stop();
    assert_eq!(registry.running(), 0);
    Ok(())
}

#[test]
fn a_capability_the_extension_lacks_is_named() -> TestResult {
    extraction::isolate()?;
    let program = SessionProgram::from_binary(std::fs::read(EXECUTABLE)?);
    let registry = SessionRegistry::default();
    let key = SessionKey::package(1, "test.package");
    let message = |result| match result {
        Err(ExtensionError::Incompatible(message)) => message,
        other => format!("{other:?}"),
    };
    let text = message(registry.package(&key, &program, "language.hover").map(drop));
    assert!(text.contains("language.hover"), "{text}");
    // A capability the manifest needs is refused at the start, which is not tried again until
    // the failure is forgotten.
    let needy = program
        .clone()
        .requiring(vec!["language.diagnostics".into()]);
    let text = message(registry.package(&key, &needy, "ui.views").map(drop));
    assert!(text.contains("language.diagnostics"), "{text}");
    assert!(matches!(
        registry.package(&key, &program, "ui.views"),
        Err(ExtensionError::Stopped)
    ));
    registry.forget_failures("test.package");
    let session = registry.package(&key, &program, "ui.views")?;
    // Forgetting failures leaves a running session alone.
    registry.forget_failures("test.package");
    assert!(Arc::ptr_eq(
        &session,
        &registry.package(&key, &program, "ui.views")?
    ));
    Ok(())
}
