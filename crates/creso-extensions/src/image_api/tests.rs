use std::fs;

use super::*;

const TEST_TOOL: &[u8] = br#"#!/bin/sh
request=$(/bin/cat)
field() {
    printf '%s' "$request" | /usr/bin/sed -E 's/.*"'"$1"'":"([^"]+)".*/\1/'
}
source=$(field source)
case "$request" in
    *'"type":"prepare"'*)
        /bin/cp "$source" "$(field preview)" || return 1
        printf '%s' '{"type":"prepared","size":{"width":2,"height":3},"preview_size":{"width":2,"height":3}}'
        ;;
    *'"command":"fail"'*)
        printf '%s' '{"type":"error","message":"test failure"}'
        ;;
    *'"type":"resize"'*'"scale_percent":50'*)
        printf '%s' 'smaller' > "$(field output)"
        printf '%s' '{"type":"saved"}'
        ;;
    *'"type":"transform"'*)
        /bin/cp "$source" "$(field output)" || return 1
        printf '%s' '{"type":"saved"}'
        ;;
esac
"#;

#[test]
fn exports_the_prepared_snapshot_without_replacing_files() -> Result<(), ExtensionError> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("original.png");
    let target = dir.path().join("edited.png");
    fs::write(&source, b"snapshot")?;
    let tool = ImageTool::from_binary(TEST_TOOL)?;
    let preview = tool.prepare(&source, RasterFormat::Png)?;
    assert_eq!(fs::read(preview.preview())?, b"snapshot");
    fs::write(&source, b"new source")?;
    let selection = ImageOperation::Selection(ImageSelection {
        x: 0,
        y: 1,
        width: 2,
        height: 2,
    });

    assert!(
        preview
            .export("fail".into(), selection.clone(), &target)
            .is_err()
    );
    assert!(!target.exists());
    assert!(
        preview
            .export("crop".into(), selection.clone(), &source)
            .is_err()
    );
    assert_eq!(fs::read(&source)?, b"new source");
    assert!(
        preview
            .export(
                "crop".into(),
                selection.clone(),
                &target.with_extension("jpg")
            )
            .is_err()
    );
    assert_eq!(preview.export("crop".into(), selection, &target)?, 8);
    assert_eq!(fs::read(&target)?, b"snapshot");

    let resized = dir.path().join("small.png");
    let operation = ImageOperation::Resize(ResizeSettings {
        scale_percent: 50,
        jpeg_quality: None,
    });
    assert_eq!(preview.source_bytes(), 8);
    assert_eq!(preview.export("resize".into(), operation, &resized)?, 7);
    assert_eq!(fs::read(resized)?, b"smaller");
    Ok(())
}

#[test]
fn copies_get_the_mode_of_an_ordinary_new_file() -> Result<(), ExtensionError> {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("original.png");
    fs::write(&source, b"snapshot")?;
    let default_mode = fs::metadata(&source)?.permissions().mode() & 0o777;
    let preview = ImageTool::from_binary(TEST_TOOL)?.prepare(&source, RasterFormat::Png)?;
    let target = dir.path().join("copy.png");
    let selection = ImageOperation::Selection(ImageSelection {
        x: 0,
        y: 0,
        width: 2,
        height: 3,
    });

    // Regression: the copy used to keep the temp file's owner-only mode (0o600).
    preview.export("crop".into(), selection, &target)?;
    assert_eq!(
        fs::metadata(&target)?.permissions().mode() & 0o777,
        default_mode
    );
    Ok(())
}
