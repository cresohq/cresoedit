use super::*;

/// A canonicalizer that resolves nothing, so the formatting tests need no files.
fn unresolved(path: &Path) -> PathBuf {
    path.to_path_buf()
}

#[test]
fn absolute_path_keeps_full_location() {
    let path = Path::new("/Users/dev/project/src/main.rs");
    assert_eq!(absolute_path_text(path), path.display().to_string());
}

#[test]
fn relative_path_strips_project_root() {
    let root = Path::new("/Users/dev/project");
    let path = root.join("src/main.rs");
    assert_eq!(
        relative_path_text(&path, Some(root)),
        String::from("src/main.rs")
    );
}

#[test]
fn relative_path_falls_back_outside_project() {
    let root = Path::new("/Users/dev/project");
    let path = Path::new("/tmp/notes.txt");
    assert_eq!(
        relative_path_text(path, Some(root)),
        absolute_path_text(path)
    );
    assert_eq!(relative_path_text(path, None), absolute_path_text(path));
}

#[test]
fn join_path_texts_uses_newlines() {
    assert_eq!(
        join_path_texts([String::from("src/a.rs"), String::from("src/b.rs"),]),
        "src/a.rs\nsrc/b.rs"
    );
}

#[test]
fn line_location_appends_the_one_based_line() {
    let root = Path::new("/Users/dev/project");
    let path = root.join("src/main.rs");
    let relative = relative_text_with(&path, Some(root), unresolved);
    assert_eq!(with_line(&relative, 1), "src/main.rs:1");
    assert_eq!(with_line(&relative, 42), "src/main.rs:42");
    let absolute = absolute_text_with(&path, unresolved);
    assert_eq!(with_line(&absolute, 1), format!("{}:1", path.display()));
}

#[test]
fn line_location_keeps_spaces_and_non_ascii_names() {
    let root = Path::new("/Users/dev/my project");
    let path = root.join("docs/Größe 日本.md");
    let relative = relative_text_with(&path, Some(root), unresolved);
    assert_eq!(with_line(&relative, 7), "docs/Größe 日本.md:7");
    let absolute = absolute_text_with(&path, unresolved);
    assert_eq!(with_line(&absolute, 7), format!("{}:7", path.display()));
}

#[test]
fn relative_line_location_outside_the_project_is_absolute() {
    let root = Path::new("/Users/dev/project");
    let path = Path::new("/tmp/notes.txt");
    let relative = relative_text_with(path, Some(root), unresolved);
    assert_eq!(with_line(&relative, 3), "/tmp/notes.txt:3");
    assert_eq!(
        with_line(&relative_text_with(path, None, unresolved), 3),
        "/tmp/notes.txt:3"
    );
}

#[test]
fn relative_path_matches_through_resolved_roots() {
    // The project is opened through a link (`/link`) to its real folder (`/real`).
    let resolve = |path: &Path| {
        path.strip_prefix("/link")
            .map_or_else(|_| path.to_path_buf(), |rest| Path::new("/real").join(rest))
    };
    let text = relative_text_with(
        Path::new("/real/src/lib.rs"),
        Some(Path::new("/link")),
        resolve,
    );
    assert_eq!(text, "src/lib.rs");
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "test sets up a throwaway folder synchronously"
)]
fn resolved_line_location_uses_real_files() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let file = root.join("src dir").join("ünï.rs");
    std::fs::create_dir_all(file.parent().ok_or("no parent")?)?;
    std::fs::write(&file, "fn main() {}\n")?;

    assert_eq!(
        resolve_line_location(&file, Some(&root), 1, true),
        format!("src dir{}ünï.rs:1", std::path::MAIN_SEPARATOR)
    );
    assert_eq!(
        resolve_line_location(&file, Some(&root), 12, false),
        format!("{}:12", creso_ssh::path::plain(&file))
    );
    let outside = tempfile::tempdir()?;
    let other = outside.path().canonicalize()?.join("notes.txt");
    std::fs::write(&other, "notes\n")?;
    assert_eq!(
        resolve_line_location(&other, Some(&root), 5, true),
        format!("{}:5", creso_ssh::path::plain(&other))
    );
    Ok(())
}
