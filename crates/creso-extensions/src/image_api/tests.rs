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
    let selection = ImageSelection {
        x: 0,
        y: 1,
        width: 2,
        height: 2,
    };

    assert!(preview.export("fail".into(), selection, &target).is_err());
    assert!(!target.exists());
    assert!(preview.export("crop".into(), selection, &source).is_err());
    assert_eq!(fs::read(&source)?, b"new source");
    assert!(
        preview
            .export("crop".into(), selection, &target.with_extension("jpg"))
            .is_err()
    );
    preview.export("crop".into(), selection, &target)?;
    assert_eq!(fs::read(&target)?, b"snapshot");
    Ok(())
}
