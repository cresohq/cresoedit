use std::error::Error;

use super::*;

fn contribution(id: &str, kind: ViewKind, when: &[&str]) -> ViewContribution {
    ViewContribution {
        id: id.into(),
        kind,
        title: "Statistics".into(),
        when: when.iter().map(|&text| text.to_owned()).collect(),
    }
}

/// A program that cannot start, to prove that nothing tries to start it.
fn missing_program() -> SessionProgram {
    SessionProgram::from_binary(Vec::new())
}

#[test]
fn contributions_are_validated() {
    assert!(
        contribution("files", ViewKind::Status, &["project"])
            .validate()
            .is_ok()
    );
    assert!(
        contribution("Files", ViewKind::Status, &[])
            .validate()
            .is_err()
    );
    assert!(
        contribution("files", ViewKind::Tree, &["sometimes"])
            .validate()
            .is_err()
    );
    assert!(
        contribution("browser", ViewKind::Panel, &["project"])
            .validate()
            .is_ok()
    );
    assert!(ViewKind::Panel.is_sidebar() && ViewKind::Tree.is_sidebar());
    assert!(!ViewKind::Status.is_sidebar());
    let mut untitled = contribution("files", ViewKind::Tree, &[]);
    untitled.title = " ".into();
    assert!(untitled.validate().is_err());
}

#[test]
fn hidden_views_start_nothing_and_queue_nothing() -> Result<(), Box<dyn Error>> {
    let registry = Arc::new(SessionRegistry::default());
    let views = LiveViews::new(
        1,
        "test.stats",
        missing_program(),
        &[
            contribution("count", ViewKind::Status, &["project", "!remote"]),
            contribution("tree", ViewKind::Tree, &[]),
        ],
        &[Topic::Project, Topic::Saved],
        Arc::clone(&registry),
    )?;
    let local = WindowContext {
        project: Some(ProjectContext {
            root: "/p".into(),
            remote: false,
        }),
        active_file: None,
        ..WindowContext::default()
    };
    let spec = views.views().first().ok_or("no view")?;
    assert!(spec.applies(&local) && !spec.applies(&WindowContext::default()));
    views.update_context(&local);
    views.saved("/p/a");
    assert!(!views.has_pending());
    views.flush()?;
    assert!(matches!(
        views.render("count"),
        Err(ExtensionError::Stopped)
    ));
    assert_eq!(registry.running(), 0);
    assert!(!views.set_visible("unknown", true));
    assert!(views.set_visible("count", true));
    assert!(!views.set_visible("count", true));
    // The program is empty, so the first request fails to start it and nothing keeps running.
    assert!(views.render("count").is_err());
    assert!(views.set_visible("count", false));
    assert!(!views.any_visible());
    Ok(())
}

#[test]
fn clicks_may_only_open_web_pages() {
    let answer = |action| is_click_answer(&Activation::new().with_action(action));
    assert!(is_click_answer(&Activation::new().with_message("Done")));
    assert!(answer(HostAction::OpenUrl {
        url: "https://github.com/cresohq/cresoedit".into()
    }));
    assert!(!answer(HostAction::OpenUrl {
        url: "file:///etc/passwd".into()
    }));
    assert!(!answer(HostAction::OpenFile {
        path: "src/main.rs".into()
    }));
}
