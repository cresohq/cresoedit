use super::*;

fn context(remote: Option<bool>, language: Option<&str>) -> WindowContext {
    WindowContext {
        project: remote.map(|remote| ProjectContext {
            root: "/p".into(),
            remote,
        }),
        active_file: language.map(|language| ActiveFile {
            path: "/p/a.rs".into(),
            language: language.into(),
        }),
        ..WindowContext::default()
    }
}

fn holds(text: &str, context: &WindowContext) -> Result<bool, InvalidCondition> {
    Ok(Condition::parse(text)?.holds(context))
}

#[test]
fn terms_and_negation_follow_the_context() -> Result<(), InvalidCondition> {
    let when = parse_all(&["project".into(), "!remote".into(), "language:rust".into()])?;
    assert!(all_hold(&when, &context(Some(false), Some("rust"))));
    assert!(!all_hold(&when, &context(Some(true), Some("rust"))));
    assert!(!all_hold(&when, &context(Some(false), Some("toml"))));
    assert!(!all_hold(&when, &context(None, Some("rust"))));
    assert!(all_hold(&[], &WindowContext::default()));
    assert!(holds("remote", &context(Some(true), None))?);
    assert!(!holds("local", &context(None, None))?);
    assert!(holds("!file", &context(Some(true), None))?);
    assert!(holds("extension:rs", &context(None, Some("rust")))?);
    assert!(holds("extension:RS", &context(None, Some("rust"))).is_err());
    assert!(!holds("extension:md", &context(None, Some("rust")))?);
    Ok(())
}

#[test]
fn a_menu_target_replaces_the_focused_file() -> Result<(), InvalidCondition> {
    let mut on_markdown = context(Some(false), Some("rust"));
    on_markdown.target = Some(MenuTarget {
        path: "/p/README.MD".into(),
        is_folder: false,
        language: "markdown".into(),
    });
    assert!(holds("file", &on_markdown)?);
    assert!(!holds("folder", &on_markdown)?);
    assert!(holds("language:markdown", &on_markdown)?);
    assert!(!holds("language:rust", &on_markdown)?);
    assert!(holds("extension:md", &on_markdown)?);

    let mut on_folder = context(Some(false), Some("rust"));
    on_folder.target = Some(MenuTarget {
        path: "/p/src.d".into(),
        is_folder: true,
        language: String::new(),
    });
    assert!(holds("folder", &on_folder)?);
    assert!(!holds("file", &on_folder)?);
    assert!(!holds("extension:d", &on_folder)?);
    assert!(!holds("language:rust", &on_folder)?);
    Ok(())
}

#[test]
fn selection_and_dotfiles() -> Result<(), InvalidCondition> {
    let mut editor = context(None, Some("plaintext"));
    assert!(!holds("selection", &editor)?);
    editor.selection = true;
    assert!(holds("selection", &editor)?);
    assert!(Condition::parse("selection")?.menu_only());
    assert!(Condition::parse("!folder")?.menu_only());
    assert!(!Condition::parse("extension:md")?.menu_only());

    editor.active_file = Some(ActiveFile {
        path: "/p/.env".into(),
        language: "plaintext".into(),
    });
    assert!(!holds("extension:env", &editor)?);
    Ok(())
}

#[test]
fn unknown_terms_are_rejected() {
    for text in [
        "",
        "!",
        "projects",
        "language:",
        "language:Rust",
        "extension:",
        "extension:.md",
        "extension:a/b",
        "file && project",
    ] {
        assert!(Condition::parse(text).is_err(), "{text}");
    }
}
