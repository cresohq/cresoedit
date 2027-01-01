use std::error::Error;
use std::fs;
use std::path::PathBuf;

use tempfile::tempdir;

use super::{
    AppSession, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, SCHEMA_VERSION, WindowGeometry, WindowMode,
    WindowSession, WindowView,
};

#[test]
fn missing_session_file_loads_as_empty() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let loaded = AppSession::load(&dir.path().join("session.toml"))?;
    assert_eq!(loaded.windows, Vec::new());
    Ok(())
}

#[test]
fn invalid_sessions_fall_back_and_are_preserved_on_the_next_save() -> Result<(), Box<dyn Error>> {
    let inputs: &[&[u8]] = &[
        b"[[windows]\n",
        b"\xff\x00",
        b"schema_version = 8\nwindows = []\n",
        b"[[windows]]\nnew_layout = true\n",
        b"schema_version = 1\nwindows = \"none\"\n",
        b"some_other_format = []\n",
        b"",
    ];
    for raw in inputs {
        let dir = tempdir()?;
        let path = dir.path().join("session.toml");
        fs::write(&path, raw)?;
        assert!(AppSession::load(&path).is_err());
        assert_eq!(AppSession::load_or_empty(&path).windows, Vec::new());
        assert_eq!(fs::read(&path)?, *raw);

        let next = AppSession {
            schema_version: SCHEMA_VERSION,
            windows: vec![WindowSession::default()],
        };
        next.save_to(&path)?;
        next.save_to(&path)?;
        assert_eq!(AppSession::load(&path)?, next);
        let backups = fs::read_dir(dir.path())?
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("session-recovery-")
            })
            .collect::<Vec<_>>();
        assert_eq!(backups.len(), 1);
        assert_eq!(
            fs::read(backups.first().ok_or("missing recovery file")?.path())?,
            *raw
        );
    }
    Ok(())
}

/// Windows that could not be read must not be replaced by the ones open now.
#[cfg(unix)]
#[test]
fn a_session_that_cannot_be_read_is_not_saved_over() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempdir()?;
    let path = dir.path().join("session.toml");
    let saved = AppSession {
        schema_version: SCHEMA_VERSION,
        windows: vec![WindowSession::default()],
    };
    saved.save_to(&path)?;
    let before = fs::read(&path)?;
    // Writable, so only the failed read can stop the save.
    fs::set_permissions(&path, fs::Permissions::from_mode(0o200))?;
    if fs::read(&path).is_ok() {
        return Ok(()); // Root reads everything.
    }
    let loaded = AppSession::load_or_empty(&path);
    let result = loaded.save_to(&path);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    assert_eq!(loaded.windows, Vec::new());
    assert!(result.is_err());
    assert_eq!(fs::read(&path)?, before);
    Ok(())
}

/// Regression for #240: a window mode written by a newer version used to fail the whole file, so
/// every window, project, and tab of the session was dropped after a downgrade.
#[test]
fn an_unknown_window_mode_reads_as_windowed_and_keeps_the_session() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("session.toml");
    fs::write(
        &path,
        r#"
schema_version = 1

[[windows]]
project_path = "/tmp/project"
open_files = ["/tmp/project/main.rs"]
[windows.geometry]
x = 10
y = 20
width = 900
height = 700
mode = "picture_in_picture"
display_uuid = "display-1"
"#,
    )?;
    let session = AppSession::load(&path)?;
    let [window] = session.windows.as_slice() else {
        return Err("expected the saved window".into());
    };
    assert_eq!(window.open_files, [PathBuf::from("/tmp/project/main.rs")]);
    let geometry = window.geometry.as_ref().ok_or("missing geometry")?;
    assert_eq!(geometry.mode, WindowMode::Windowed);
    assert!((geometry.width - 900.0).abs() < f32::EPSILON);
    assert_eq!(geometry.display_uuid.as_deref(), Some("display-1"));
    Ok(())
}

/// Regression for #240: one window that cannot be read is left out instead of dropping the
/// other windows.
#[test]
fn an_unreadable_window_does_not_drop_the_others() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("session.toml");
    fs::write(
        &path,
        r#"
schema_version = 1

[[windows]]
open_files = ["/tmp/one.txt"]

[[windows]]
open_files = "/tmp/broken.txt"

[[windows]]
open_files = ["/tmp/three.txt"]
[windows.geometry]
x = "left"
y = 0
width = 800
height = 600
"#,
    )?;
    let session = AppSession::load(&path)?;
    let [window] = session.windows.as_slice() else {
        return Err("expected only the readable window".into());
    };
    assert_eq!(window.open_files, [PathBuf::from("/tmp/one.txt")]);

    let next = AppSession {
        schema_version: SCHEMA_VERSION,
        windows: vec![WindowSession::default()],
    };
    next.save_to(&path)?;
    assert_eq!(AppSession::load(&path)?, next);
    Ok(())
}

#[test]
fn invalid_geometry_and_active_path_keep_the_remaining_window_state() -> Result<(), Box<dyn Error>>
{
    let dir = tempdir()?;
    let path = dir.path().join("session.toml");
    fs::write(
        &path,
        r#"
schema_version = 1

[[windows]]
open_files = ["/tmp/one.txt", "/tmp/one.txt", "/tmp/two.txt"]
active_file = "/tmp/not-open.txt"
[windows.geometry]
x = nan
y = 0
width = 800
height = 600

[[windows]]
open_files = ["/tmp/three.txt"]
active_file = "/tmp/three.txt"
"#,
    )?;
    let session = AppSession::load(&path)?;
    let first = session.windows.first().ok_or("missing first window")?;
    assert_eq!(
        first.open_files,
        [PathBuf::from("/tmp/one.txt"), PathBuf::from("/tmp/two.txt")]
    );
    assert!(first.active_file.is_none());
    assert!(first.geometry.is_none());
    let second = session.windows.get(1).ok_or("missing second window")?;
    assert_eq!(
        second.active_file.as_deref(),
        Some(std::path::Path::new("/tmp/three.txt"))
    );
    Ok(())
}

#[test]
fn fields_from_a_newer_version_are_ignored_and_the_rest_restores() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("session.toml");
    fs::write(
        &path,
        r#"
schema_version = 1
focused_window = 0

[[windows]]
project_path = "/tmp/project"
open_files = ["/tmp/project/main.rs"]
split_layout = { kind = "columns" }
[windows.geometry]
x = 10
y = 20
width = 900
height = 700
mode = "maximized"
scale = 1.5
"#,
    )?;
    let session = AppSession::load(&path)?;
    let window = session.windows.first().ok_or("missing window")?;
    assert_eq!(
        window.project_path.as_deref(),
        Some(std::path::Path::new("/tmp/project"))
    );
    assert_eq!(window.open_files, [PathBuf::from("/tmp/project/main.rs")]);
    let geometry = window.geometry.as_ref().ok_or("missing geometry")?;
    assert_eq!(geometry.mode, WindowMode::Maximized);
    assert!((geometry.width - 900.0).abs() < f32::EPSILON);
    Ok(())
}

#[test]
fn multi_window_session_round_trips_preserving_order_and_geometry() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("session.toml");

    let session = AppSession {
        windows: vec![
            WindowSession {
                project_path: Some(PathBuf::from("/tmp/project-alpha")),
                open_files: vec![
                    PathBuf::from("/tmp/project-alpha/src/main.rs"),
                    PathBuf::from("/tmp/project-alpha/Cargo.toml"),
                    PathBuf::from("/tmp/project-alpha/src/main.rs"),
                ],
                active_file: Some(PathBuf::from("/tmp/project-alpha/Cargo.toml")),
                geometry: Some(WindowGeometry {
                    x: 80.0,
                    y: 60.0,
                    width: 1400.0,
                    height: 900.0,
                    mode: WindowMode::Windowed,
                    display_uuid: Some(String::from("display-1")),
                }),
                ..WindowSession::default()
            },
            WindowSession {
                project_path: Some(PathBuf::from("/tmp/project-beta")),
                open_files: vec![PathBuf::from("/tmp/project-beta/index.ts")],
                active_file: Some(PathBuf::from("/tmp/project-beta/index.ts")),
                geometry: Some(WindowGeometry {
                    x: 120.0,
                    y: 90.0,
                    width: 1280.0,
                    height: 800.0,
                    mode: WindowMode::Fullscreen,
                    display_uuid: Some(String::from("display-2")),
                }),
                ..WindowSession::default()
            },
            WindowSession {
                project_path: None,
                open_files: vec![PathBuf::from("/tmp/scratch.md")],
                active_file: Some(PathBuf::from("/tmp/scratch.md")),
                geometry: None,
                ..WindowSession::default()
            },
        ],
        ..AppSession::default()
    };

    session.save_to(&path)?;
    let reloaded = AppSession::load(&path)?;
    assert_eq!(reloaded.windows.len(), 3);

    let first = reloaded.windows.first().ok_or("missing first window")?;
    assert_eq!(
        first.project_path.as_deref(),
        Some(PathBuf::from("/tmp/project-alpha").as_path())
    );
    assert_eq!(
        first.open_files,
        vec![
            PathBuf::from("/tmp/project-alpha/src/main.rs"),
            PathBuf::from("/tmp/project-alpha/Cargo.toml"),
        ]
    );
    assert_eq!(
        first.active_file.as_deref(),
        Some(PathBuf::from("/tmp/project-alpha/Cargo.toml").as_path())
    );

    let second = reloaded.windows.get(1).ok_or("missing second window")?;
    assert_eq!(
        second.project_path.as_deref(),
        Some(PathBuf::from("/tmp/project-beta").as_path())
    );
    assert_eq!(
        second.geometry.as_ref().map(|g| g.mode),
        Some(WindowMode::Fullscreen)
    );
    assert_eq!(
        second
            .geometry
            .as_ref()
            .and_then(|g| g.display_uuid.as_deref()),
        Some("display-2")
    );

    let third = reloaded.windows.get(2).ok_or("missing third window")?;
    assert!(third.project_path.is_none());
    assert_eq!(third.open_files, vec![PathBuf::from("/tmp/scratch.md")]);
    Ok(())
}

#[test]
fn geometry_sanitization_rejects_non_finite_and_clamps_minimums() {
    let invalid = WindowGeometry {
        x: f32::NAN,
        y: 10.0,
        width: 1200.0,
        height: 800.0,
        mode: WindowMode::Windowed,
        display_uuid: None,
    };
    assert!(invalid.sanitized().is_none());

    let tiny = WindowGeometry {
        x: 20.0,
        y: 40.0,
        width: 50.0,
        height: 20.0,
        mode: WindowMode::Maximized,
        display_uuid: Some(String::from("   ")),
    };
    let cleaned = tiny.sanitized();
    assert!(cleaned.is_some());
    if let Some(geom) = cleaned {
        assert!((geom.width - MIN_WINDOW_WIDTH).abs() < f32::EPSILON);
        assert!((geom.height - MIN_WINDOW_HEIGHT).abs() < f32::EPSILON);
        assert!(geom.display_uuid.is_none());
        assert_eq!(geom.mode, WindowMode::Maximized);
    }
}

/// Regression for #233: one path that is not valid UTF-8 used to fail the whole `session.toml`
/// write.
#[cfg(unix)]
#[test]
fn non_utf8_paths_are_left_out_and_the_rest_of_the_session_is_saved() -> Result<(), Box<dyn Error>>
{
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    use crate::{EditorSession, FileView, LayoutNode};

    let dir = tempdir()?;
    let path = dir.path().join("session.toml");
    let bad_file = PathBuf::from(OsString::from_vec(b"/tmp/project/f\xff.txt".to_vec()));
    let bad_root = PathBuf::from(OsString::from_vec(b"/tmp/root\xff".to_vec()));
    let good_file = PathBuf::from("/tmp/project/main.rs");
    let session = AppSession {
        windows: vec![
            WindowSession {
                project_path: Some(PathBuf::from("/tmp/project")),
                open_files: vec![good_file.clone(), bad_file.clone()],
                active_file: Some(bad_file.clone()),
                editor: EditorSession {
                    layout: vec![LayoutNode::pane(
                        vec![good_file.clone(), bad_file.clone()],
                        Some(bad_file.clone()),
                    )],
                    focused_pane: 0,
                    files: vec![
                        FileView {
                            path: bad_file,
                            line: 4,
                            ..FileView::default()
                        },
                        FileView {
                            path: good_file.clone(),
                            line: 9,
                            ..FileView::default()
                        },
                    ],
                },
                ..WindowSession::default()
            },
            WindowSession {
                project_path: Some(bad_root),
                ..WindowSession::default()
            },
        ],
        ..AppSession::default()
    };

    session.save_to(&path)?;

    let reloaded = AppSession::load(&path)?;
    let [window] = reloaded.windows.as_slice() else {
        return Err("expected only the window with a UTF-8 project".into());
    };
    assert_eq!(window.open_files, vec![good_file.clone()]);
    assert_eq!(window.active_file, None);
    assert_eq!(
        window.editor.layout,
        vec![LayoutNode::pane(vec![good_file.clone()], None)]
    );
    let lines: Vec<_> = window
        .editor
        .files
        .iter()
        .map(|view| (view.path.clone(), view.line))
        .collect();
    assert_eq!(lines, vec![(good_file, 9)]);
    Ok(())
}

#[test]
fn the_view_of_a_window_is_saved_and_an_unknown_one_costs_nothing_else()
-> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("session.toml");
    let window = WindowSession {
        project_path: Some(PathBuf::from("/tmp/project")),
        ..WindowSession::default()
    };
    let changed = WindowSession {
        view: Some(WindowView::Agent),
        overview: true,
        ..window.clone()
    };
    assert!(window.differs_from(&changed, false));
    let session = AppSession {
        windows: vec![changed],
        ..AppSession::default()
    };
    session.save_to(&path)?;
    assert_eq!(AppSession::load(&path)?, session);

    let text = std::fs::read_to_string(&path)?;
    std::fs::write(&path, text.replace("\"agent\"", "\"something_newer\""))?;
    let reloaded = AppSession::load(&path)?;
    let window = reloaded.windows.first().ok_or("missing window")?;
    assert_eq!(window.view, None);
    assert!(window.overview);
    assert_eq!(
        window.project_path.as_deref(),
        Some("/tmp/project".as_ref())
    );
    Ok(())
}
