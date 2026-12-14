//! Host runtime tests against a fake paged-document extension (`tests/support/fake_paged.rs`).
#![cfg(unix)]

#[path = "support/extraction.rs"]
mod extraction;

use std::error::Error;
use std::fs;
use std::path::Path;
use std::time::Duration;

use creso_extensions::ExtensionError;
use creso_extensions::paged_api::{
    Markup, MarkupColor, PageRotation, PagedDocumentTool, PagedSession, RenderClip, RenderRequest,
    SavePage, SaveTarget, Timeouts,
};

type TestResult = Result<(), Box<dyn Error>>;

fn tool() -> Result<PagedDocumentTool, Box<dyn Error>> {
    extraction::isolate()?;
    let bytes = fs::read(env!("CARGO_BIN_EXE_creso-fake-paged-extension"))?;
    Ok(
        PagedDocumentTool::from_binary(bytes).with_timeouts(Timeouts {
            open: Duration::from_secs(10),
            request: Duration::from_millis(1500),
            save: Duration::from_secs(10),
            close: Duration::from_secs(1),
        }),
    )
}

fn open(dir: &Path, contents: &[u8]) -> Result<PagedSession, Box<dyn Error>> {
    let path = dir.join("doc.pdf");
    fs::write(&path, contents)?;
    Ok(tool()?.open(&path)?)
}

const fn render(scale: f32) -> RenderRequest {
    RenderRequest {
        page: 0,
        rotation: PageRotation::None,
        scale,
        clip: None,
    }
}

#[test]
fn opens_renders_reads_text_and_searches_in_chunks() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut session = open(dir.path(), b"%PDF fake")?;
    assert_eq!(session.pages().len(), 3);
    let generation = session.generation().current();
    let page = session
        .render(
            RenderRequest {
                rotation: PageRotation::Clockwise,
                ..render(2.0)
            },
            generation,
        )?
        .ok_or("render was dropped")?;
    assert_eq!((page.width, page.height), (400, 200));
    assert_eq!(page.bgra.len(), 400 * 200 * 4);
    let tile = session
        .render(
            RenderRequest {
                clip: Some(RenderClip {
                    x: 10,
                    y: 20,
                    width: 30,
                    height: 40,
                }),
                ..render(1.0)
            },
            generation,
        )?
        .ok_or("tile was dropped")?;
    assert_eq!((tile.width, tile.height), (30, 40));
    assert!(
        session
            .render(
                RenderRequest {
                    clip: Some(RenderClip {
                        x: 90,
                        y: 0,
                        width: 20,
                        height: 10,
                    }),
                    ..render(1.0)
                },
                generation,
            )
            .is_err()
    );
    assert_eq!(session.text(1)?.len(), 2);
    let first = session.search("Hi", false, 0)?;
    assert_eq!(first.hits.len(), 3);
    assert_eq!(first.next_page, None);
    session.close();
    Ok(())
}

#[test]
fn stale_renders_are_dropped_before_they_are_sent() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut session = open(dir.path(), b"%PDF fake")?;
    let generations = session.generation();
    let old = generations.current();
    let new = generations.bump();
    // A stale request would hang the fake (scale 7) if it were sent.
    assert_eq!(session.render(render(7.0), old)?, None);
    assert!(session.render(render(1.0), new)?.is_some());
    Ok(())
}

#[test]
fn timeouts_crashes_and_bad_output_restart_the_process() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut session = open(dir.path(), b"%PDF fake")?;
    let generation = session.generation().current();

    assert!(matches!(
        session.render(render(7.0), generation),
        Err(ExtensionError::Timeout)
    ));
    assert!(!session.is_running());
    assert!(session.render(render(1.0), generation)?.is_some());

    assert!(session.render(render(8.0), generation).is_err());
    assert!(!session.is_running());
    assert!(session.render(render(1.0), generation)?.is_some());

    assert!(matches!(
        session.render(render(9.0), generation),
        Err(ExtensionError::InvalidResponse)
    ));
    assert!(!session.is_running());

    assert!(matches!(
        session.text(2),
        Err(ExtensionError::ResponseTooLarge)
    ));
    assert_eq!(session.text(0)?.len(), 2);
    Ok(())
}

#[test]
fn extension_errors_reach_the_caller() -> TestResult {
    let dir = tempfile::tempdir()?;
    let error = open(dir.path(), b"password protected").err();
    assert!(error.is_some_and(|error| error.to_string().contains("password-protected")));
    Ok(())
}

#[test]
fn saves_in_place_and_refuses_after_an_external_change() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("doc.pdf");
    let mut session = open(dir.path(), b"%PDF fake")?;
    let pages = vec![
        SavePage {
            source: 2,
            rotation: PageRotation::Half,
        },
        SavePage {
            source: 0,
            rotation: PageRotation::None,
        },
    ];
    let markup = vec![Markup::Highlight {
        page: 0,
        quads: vec![[1.0, 1.0, 5.0, 3.0]],
        color: MarkupColor([255, 215, 54]),
    }];
    assert!(
        session
            .save(Vec::new(), Vec::new(), &SaveTarget::InPlace)
            .is_err()
    );
    let written = session.save(pages.clone(), markup, &SaveTarget::InPlace)?;
    assert_eq!(path, written);
    assert_eq!(fs::read(&path)?, b"%PDF fake|saved 2 pages");

    // The session still fingerprints the original, which has changed now.
    assert!(matches!(
        session.save(pages.clone(), Vec::new(), &SaveTarget::InPlace),
        Err(ExtensionError::Conflict)
    ));

    let copy = dir.path().join("copy.pdf");
    let save_as = SaveTarget::SaveAs {
        path: copy.clone(),
        overwrite: false,
    };
    session.save(pages.clone(), Vec::new(), &save_as)?;
    assert!(session.save(pages.clone(), Vec::new(), &save_as).is_err());
    session.save(
        pages,
        Vec::new(),
        &SaveTarget::SaveAs {
            path: copy.clone(),
            overwrite: true,
        },
    )?;
    assert!(fs::read(&copy)?.starts_with(b"%PDF fake"));
    let leftovers = fs::read_dir(dir.path())?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".creso-save-")
        })
        .count();
    assert_eq!(leftovers, 0);
    Ok(())
}

#[test]
fn in_place_saves_replace_the_symlink_target_and_keep_permissions() -> TestResult {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    let dir = tempfile::tempdir()?;
    let target = dir.path().join("real.pdf");
    fs::write(&target, b"%PDF real")?;
    fs::set_permissions(&target, fs::Permissions::from_mode(0o640))?;
    let link = dir.path().join("link.pdf");
    symlink(&target, &link)?;
    let mut session = tool()?.open(&link)?;
    let pages = vec![SavePage {
        source: 0,
        rotation: PageRotation::None,
    }];
    session.save(pages, Vec::new(), &SaveTarget::InPlace)?;
    assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
    assert_eq!(fs::read(&target)?, b"%PDF real|saved 1 pages");
    assert_eq!(fs::metadata(&target)?.permissions().mode() & 0o777, 0o640);
    Ok(())
}

#[test]
fn dropping_a_session_kills_the_process_and_removes_the_snapshot() -> TestResult {
    let dir = tempfile::tempdir()?;
    let session = open(dir.path(), b"%PDF fake")?;
    drop(session);
    let session = open(dir.path(), b"%PDF fake")?;
    session.close();
    Ok(())
}

#[test]
fn save_as_gives_new_files_the_default_mode_and_keeps_replaced_permissions() -> TestResult {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir()?;
    let ordinary = dir.path().join("ordinary");
    fs::write(&ordinary, b"x")?;
    let default_mode = fs::metadata(&ordinary)?.permissions().mode() & 0o777;
    let mut session = open(dir.path(), b"%PDF fake")?;
    let pages = vec![SavePage {
        source: 0,
        rotation: PageRotation::None,
    }];

    // Regression: a new file used to keep the temp file's owner-only mode (0o600).
    let copy = dir.path().join("copy.pdf");
    let new_file = SaveTarget::SaveAs {
        path: copy.clone(),
        overwrite: false,
    };
    session.save(pages.clone(), Vec::new(), &new_file)?;
    assert_eq!(
        fs::metadata(&copy)?.permissions().mode() & 0o777,
        default_mode
    );

    let existing = dir.path().join("existing.pdf");
    fs::write(&existing, b"%PDF old")?;
    fs::set_permissions(&existing, fs::Permissions::from_mode(0o640))?;
    let replace = SaveTarget::SaveAs {
        path: existing.clone(),
        overwrite: true,
    };
    session.save(pages, Vec::new(), &replace)?;
    assert!(fs::read(&existing)?.starts_with(b"%PDF fake"));
    assert_eq!(fs::metadata(&existing)?.permissions().mode() & 0o777, 0o640);
    Ok(())
}

/// Regression: a save into a folder whose name is not valid UTF-8 failed with "The extension
/// returned invalid JSON" because the staged path could not be encoded. (Such names cannot exist
/// on macOS.)
#[cfg(target_os = "linux")]
#[test]
fn saves_in_a_folder_whose_name_is_not_utf8() -> TestResult {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;
    let root = tempfile::tempdir()?;
    let dir = root.path().join(OsStr::from_bytes(b"caf\xe9"));
    fs::create_dir(&dir)?;
    let mut session = open(&dir, b"%PDF fake")?;
    let pages = vec![SavePage {
        source: 1,
        rotation: PageRotation::None,
    }];
    let written = session.save(pages.clone(), Vec::new(), &SaveTarget::InPlace)?;
    assert_eq!(written, dir.join("doc.pdf"));
    assert_eq!(fs::read(&written)?, b"%PDF fake|saved 1 pages");

    let copy = dir.join(OsStr::from_bytes(b"copy-\xff.pdf"));
    let save_as = SaveTarget::SaveAs {
        path: copy.clone(),
        overwrite: false,
    };
    assert_eq!(session.save(pages, Vec::new(), &save_as)?, copy);
    assert!(fs::read(&copy)?.starts_with(b"%PDF fake|saved 1 pages"));
    // No staged leftovers next to the documents.
    assert_eq!(fs::read_dir(&dir)?.count(), 2);
    Ok(())
}
