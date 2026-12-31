//! Views against a real session process (`tests/support/fake_session.rs`).
#![cfg(unix)]

#[path = "support/extraction.rs"]
mod extraction;

use std::error::Error;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use creso_extension_api::ui::panel::PanelEvent;
use creso_extension_api::ui::{Topic, ViewModel};
use creso_extensions::ExtensionError;
use creso_extensions::session::{RefreshSink, SessionProgram, SessionRegistry};
use creso_extensions::views::{
    LiveViews, ProjectContext, ViewContribution, ViewKind, WindowContext,
};

type TestResult = Result<(), Box<dyn Error>>;

fn views(registry: &Arc<SessionRegistry>) -> Result<LiveViews, Box<dyn Error>> {
    extraction::isolate()?;
    let bytes = std::fs::read(env!("CARGO_BIN_EXE_creso-fake-session-extension"))?;
    let view = |id: &str, kind| ViewContribution {
        id: id.into(),
        kind,
        title: "Fake".into(),
        when: Vec::new(),
    };
    Ok(LiveViews::new(
        7,
        "test.fake",
        SessionProgram::from_binary(bytes),
        &[
            view("count", ViewKind::Status),
            view("saved", ViewKind::Tree),
            view("wrong", ViewKind::Status),
            view("panel", ViewKind::Panel),
            view("broken", ViewKind::Tree),
        ],
        &[Topic::Project, Topic::Saved],
        Arc::clone(registry),
    )?)
}

fn project(root: &str, remote: bool) -> WindowContext {
    WindowContext {
        project: Some(ProjectContext {
            root: root.into(),
            remote,
        }),
        active_file: None,
        ..WindowContext::default()
    }
}

#[test]
fn visible_views_receive_context_events_and_render() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let views = views(&registry)?;
    views.update_context(&project("/work/app", false));
    assert_eq!(registry.running(), 0);
    views.set_visible("count", true);
    // A new session receives the visible view and the current project; active files are not
    // subscribed.
    assert_eq!(
        views.render("count")?,
        ViewModel::Status {
            label: "2 events".into(),
            tooltip: Some("/work/app".into()),
        }
    );
    assert_eq!(registry.running(), 1);
    views.update_context(&project("ssh://build/srv/app", true));
    views.saved("ssh://build/srv/app/main.rs");
    views.saved("ssh://build/srv/app/main.rs");
    views.set_visible("saved", true);
    let ViewModel::Tree { items, .. } = views.render("saved")? else {
        return Err("expected a tree".into());
    };
    let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(labels, ["ssh://build/srv/app/main.rs"]);
    let ViewModel::Status { tooltip, .. } = views.render("count")? else {
        return Err("expected a status".into());
    };
    assert_eq!(tooltip.as_deref(), Some("ssh://build/srv/app"));
    Ok(())
}

#[test]
fn refresh_requests_reach_the_sink_and_wrong_kinds_are_rejected() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let views = views(&registry)?;
    let (sender, refreshes) = mpsc::channel();
    views.on_refresh(RefreshSink::new(move |view| {
        let _ = sender.send(view.to_owned());
    }));
    views.set_visible("saved", true);
    let activation = views.activate("saved", Some("refresh"))?;
    assert_eq!(activation.message.as_deref(), Some("Activated"));
    assert_eq!(refreshes.recv_timeout(Duration::from_secs(60))?, "count");
    views.set_visible("wrong", true);
    assert!(matches!(
        views.render("wrong"),
        Err(ExtensionError::InvalidResponse)
    ));
    assert!(views.render("unknown").is_err());
    Ok(())
}

#[test]
fn hiding_every_view_ends_the_process() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let views = views(&registry)?;
    views.set_visible("count", true);
    views.render("count")?;
    assert_eq!(registry.running(), 1);
    views.set_visible("count", false);
    assert_eq!(registry.running(), 0);
    // Showing it again starts a fresh process that receives the current state again.
    views.set_visible("count", true);
    assert!(
        matches!(views.render("count")?, ViewModel::Status { label, .. } if label == "2 events")
    );
    views.stop();
    assert_eq!(registry.running(), 0);
    Ok(())
}

#[test]
fn panels_page_their_rows_and_report_events() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let views = views(&registry)?;
    // Hidden panels start nothing.
    assert!(views.panel_rows("panel", 0, 10, "").is_err());
    assert_eq!(registry.running(), 0);
    views.set_visible("panel", true);
    let ViewModel::Panel(model) = views.render("panel")? else {
        return Err("expected a panel".into());
    };
    assert_eq!(model.total, 250);
    let page = views.panel_rows("panel", 245, 10, "q")?;
    let titles: Vec<&str> = page.rows.iter().map(|row| row.title.as_str()).collect();
    assert_eq!(titles, ["q245", "q246", "q247", "q248", "q249"]);
    assert_eq!(page.total, 250);
    // Requests outside the limits never reach the extension.
    assert!(views.panel_rows("panel", 0, 0, "").is_err());
    assert!(views.panel_rows("panel", 0, 101, "").is_err());
    // Only panels take panel requests.
    assert!(views.panel_rows("count", 0, 10, "").is_err());
    let activation = views.panel_event("panel", PanelEvent::select("3"))?;
    assert!(activation.refresh);
    // Compare parsed JSON: the key order of the echoed event depends on whether
    // serde_json's `preserve_order` feature is unified into the build.
    let message = activation.message.ok_or("expected an event message")?;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&message)?,
        serde_json::json!({"type": "select", "row": "3"})
    );
    Ok(())
}

#[test]
fn answers_that_break_the_limits_are_rejected_and_the_session_goes_on() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let views = views(&registry)?;
    views.set_visible("panel", true);
    views.set_visible("broken", true);
    assert!(matches!(
        views.render("broken"),
        Err(ExtensionError::InvalidResponse)
    ));
    assert!(matches!(
        views.panel_rows("panel", 0, 10, "too-many"),
        Err(ExtensionError::InvalidResponse)
    ));
    assert!(matches!(
        views.panel_event("panel", PanelEvent::select("long")),
        Err(ExtensionError::InvalidResponse)
    ));
    // One bad answer does not end the session: other views keep working.
    assert_eq!(registry.running(), 1);
    assert_eq!(views.panel_rows("panel", 0, 10, "")?.rows.len(), 10);
    Ok(())
}
