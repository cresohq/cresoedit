use std::error::Error;
use std::path::PathBuf;

use super::*;

type TestResult = Result<(), Box<dyn Error>>;

const ENTRY: &str = "[Desktop Entry]\nName=CresoEdit\nExec=cresoedit %F\nIcon=cresoedit\n";

/// An unpacked archive in `prefix` and its installation.
fn unpack(prefix: &Path, kind: PackageKind) -> Result<(PathBuf, Installation), Box<dyn Error>> {
    for dir in ["bin", "lib/cresoedit", "share/applications"] {
        fs::create_dir_all(prefix.join(dir))?;
    }
    fs::write(prefix.join("bin/cresoedit"), "program")?;
    let entry = prefix.join("share/applications/cresoedit.desktop");
    fs::write(&entry, ENTRY)?;
    let target = prefix.join("lib/cresoedit");
    Ok((entry, Installation { kind, target }))
}

#[test]
fn the_shipped_entry_has_the_line_this_replaces() {
    let shipped = include_str!("../../../../packaging/linux/cresoedit.desktop");
    let text = with_full_path(shipped, Path::new("/home/u/.local/bin/cresoedit"));
    assert!(text.is_some_and(|text| text.contains("\nExec=/home/u/.local/bin/cresoedit %F\n")));
}

#[test]
#[cfg(unix)]
fn an_archive_install_gets_the_full_path_once() -> TestResult {
    let dir = tempfile::tempdir()?;
    let prefix = dir.path().join("my apps");
    let (entry, installation) = unpack(&prefix, PackageKind::Tarball)?;

    repair_menu_entry(&installation);
    let expected = ENTRY.replace(
        "Exec=cresoedit",
        &format!("Exec=\"{}\"", prefix.join("bin/cresoedit").display()),
    );
    assert_eq!(fs::read_to_string(&entry)?, expected);
    assert!(!entry.with_extension("desktop.part").exists());

    assert!(!repair(&entry, &prefix.join("bin/cresoedit"))?);
    assert_eq!(fs::read_to_string(&entry)?, expected);
    Ok(())
}

#[test]
#[cfg(unix)]
fn a_moved_install_gets_its_new_path() -> TestResult {
    let dir = tempfile::tempdir()?;
    let old = dir.path().join("old 100%");
    let (_, installation) = unpack(&old, PackageKind::Tarball)?;
    repair_menu_entry(&installation);
    let new = dir.path().join("new");
    fs::rename(&old, &new)?;

    repair_menu_entry(&Installation {
        kind: PackageKind::Tarball,
        target: new.join("lib/cresoedit"),
    });
    let entry = fs::read_to_string(new.join("share/applications/cresoedit.desktop"))?;
    let program = new.join("bin/cresoedit");
    let expected = format!("\nExec={} %F\n", program.display());
    assert!(entry.contains(&expected), "{entry}");

    // Another CresoEdit that exists is the user's choice.
    let other = Path::new("/somewhere/else/bin/cresoedit");
    assert_eq!(with_full_path(&entry, other), None);
    Ok(())
}

#[test]
fn other_packages_and_missing_files_are_left_alone() -> TestResult {
    let dir = tempfile::tempdir()?;
    for kind in [PackageKind::AppImage, PackageKind::Deb, PackageKind::System] {
        let (entry, installation) = unpack(dir.path(), kind)?;
        repair_menu_entry(&installation);
        assert_eq!(fs::read_to_string(entry)?, ENTRY);
    }
    // No program at the path the entry would name.
    let (entry, _) = unpack(dir.path(), PackageKind::Tarball)?;
    assert!(!repair(&entry, &dir.path().join("bin/missing"))?);
    assert_eq!(fs::read_to_string(&entry)?, ENTRY);
    assert!(!repair(&dir.path().join("missing.desktop"), &entry)?);
    Ok(())
}

#[test]
fn commands_of_the_user_stay() {
    let program = Path::new("/home/u/.local/bin/cresoedit");
    for exec in [
        "Exec=/opt/tools/start-cresoedit %F",
        r#"Exec="/a\\$b/bin/cresoedit" %F"#,
        "Exec=env WAYLAND_DISPLAY= cresoedit %F",
        "Exec=cresoedit-beta %F",
        "TryExec=cresoedit",
        "# Exec=cresoedit",
    ] {
        assert_eq!(with_full_path(exec, program), None, "{exec}");
    }
    assert_eq!(
        with_full_path("Exec=cresoedit", program).as_deref(),
        Some("Exec=/home/u/.local/bin/cresoedit")
    );
}

#[test]
fn paths_are_quoted_for_the_exec_line() {
    for (path, expected) in [
        (
            "/home/u/.local/bin/cresoedit",
            "/home/u/.local/bin/cresoedit",
        ),
        ("/home/ü b/cresoedit", "\"/home/ü b/cresoedit\""),
        ("/a$b/cresoedit", r#""/a\\$b/cresoedit""#),
        (r#"/a"b/cresoedit"#, r#""/a\\"b/cresoedit""#),
        (r"/a\b/cresoedit", r#""/a\\\\b/cresoedit""#),
        ("/100%/cresoedit", "\"/100%%/cresoedit\""),
    ] {
        assert_eq!(exec_quoted(path).as_deref(), Some(expected), "{path}");
    }
    assert_eq!(exec_quoted("/a=b/cresoedit"), None);
    assert_eq!(exec_quoted("/a\nb/cresoedit"), None);
}
