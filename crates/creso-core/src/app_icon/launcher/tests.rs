use super::{
    LauncherDirs, LauncherIcon, ORIGINAL_ICON_KEY, OVERRIDE_KEY, apply, restore_icon, set_icon,
};
use std::error::Error;
use std::fs;
use std::path::Path;

const ENTRY: &str = "[Desktop Entry]\nName=CresoEdit\nExec=cresoedit %F\nIcon=cresoedit\n\
StartupWMClass=cresoedit\n\n[Desktop Action new-window]\nName=New Window\nIcon=other\n";

fn png() -> Result<Vec<u8>, Box<dyn Error>> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(4, 4).write_to(&mut bytes, image::ImageFormat::Png)?;
    Ok(bytes.into_inner())
}

fn dirs(root: &Path) -> LauncherDirs {
    LauncherDirs {
        data_home: root.join("home"),
        data_dirs: vec![root.join("usr-local"), root.join("usr")],
        icon_dir: root.join("data/app-icon"),
    }
}

const DATA: &str = "/data";

#[test]
fn set_and_restore_icon_round_trip() {
    let data = Path::new(DATA);
    let changed = set_icon(ENTRY, "/data/creso-forest.png", data);
    assert!(changed.contains("Icon=/data/creso-forest.png\n"));
    assert!(changed.contains(&format!("{ORIGINAL_ICON_KEY}=cresoedit\n")));
    assert!(changed.contains("[Desktop Action new-window]\nName=New Window\nIcon=other\n"));
    let again = set_icon(&changed, "/data/legacy.png", data);
    assert!(again.contains(&format!("{ORIGINAL_ICON_KEY}=cresoedit\n")));
    assert_eq!(again.matches(ORIGINAL_ICON_KEY).count(), 1);
    assert_eq!(restore_icon(&again, data).as_deref(), Some(ENTRY));
    assert_eq!(restore_icon(ENTRY, data), None);
}

#[test]
fn entry_without_icon_loses_it_again_on_restore() {
    let entry = "[Desktop Entry]\nName=CresoEdit\n";
    let changed = set_icon(entry, "/data/x.png", Path::new(DATA));
    assert!(changed.contains("Icon=/data/x.png"));
    assert_eq!(
        restore_icon(&changed, Path::new(DATA)).as_deref(),
        Some(entry)
    );
}

#[test]
fn user_entry_is_edited_and_restored() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let dirs = dirs(root.path());
    let apps = dirs.data_home.join("applications");
    fs::create_dir_all(&apps)?;
    // An AppImage integration with its own name and an absolute icon path.
    let appimage = apps.join("appimagekit_1-CresoEdit.desktop");
    let original = ENTRY.replace("Icon=cresoedit", "Icon=/home/u/AppImages/.icons/cresoedit");
    fs::write(&appimage, &original)?;
    fs::write(apps.join("other.desktop"), "[Desktop Entry]\nIcon=other\n")?;

    let image = png()?;
    let icon = LauncherIcon::Custom {
        id: "creso-forest",
        image: &image,
    };
    assert_eq!(apply("cresoedit", icon, &dirs)?, 1);
    let png_path = dirs.icon_dir.join("creso-forest.png");
    assert!(png_path.is_file());
    let edited = fs::read_to_string(&appimage)?;
    assert!(edited.contains(&format!("Icon={}\n", png_path.display())));
    assert_eq!(
        fs::read_to_string(apps.join("other.desktop"))?,
        "[Desktop Entry]\nIcon=other\n"
    );
    assert_eq!(
        apply("cresoedit", icon, &dirs)?,
        0,
        "nothing left to change"
    );

    let legacy = LauncherIcon::Custom {
        id: "legacy",
        image: &image,
    };
    apply("cresoedit", legacy, &dirs)?;
    assert!(!png_path.exists(), "the previous icon is removed");

    assert_eq!(apply("cresoedit", LauncherIcon::Default, &dirs)?, 1);
    assert_eq!(fs::read_to_string(&appimage)?, original);
    assert!(fs::read_dir(&dirs.icon_dir)?.next().is_none());
    Ok(())
}

#[test]
fn system_entry_gets_a_user_copy_that_restore_deletes() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let dirs = dirs(root.path());
    let system_apps = root.path().join("usr/applications");
    fs::create_dir_all(&system_apps)?;
    fs::write(system_apps.join("cresoedit.desktop"), ENTRY)?;

    let image = png()?;
    let icon = LauncherIcon::Custom {
        id: "creso-mist",
        image: &image,
    };
    assert_eq!(apply("cresoedit", icon, &dirs)?, 1);
    let copy = dirs.data_home.join("applications/cresoedit.desktop");
    let text = fs::read_to_string(&copy)?;
    assert!(text.contains(&format!("{OVERRIDE_KEY}=true")));
    assert!(text.contains("creso-mist.png"));

    // A newer package changes its entry: the copy follows on the next apply.
    fs::write(
        system_apps.join("cresoedit.desktop"),
        ENTRY.replace("Exec=cresoedit %F", "Exec=/opt/cresoedit %F"),
    )?;
    assert_eq!(apply("cresoedit", icon, &dirs)?, 1);
    assert!(fs::read_to_string(&copy)?.contains("Exec=/opt/cresoedit %F"));

    assert_eq!(apply("cresoedit", LauncherIcon::Default, &dirs)?, 1);
    assert!(!copy.exists());
    assert!(system_apps.join("cresoedit.desktop").is_file());
    Ok(())
}

#[test]
fn default_icon_without_changes_touches_nothing() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let dirs = dirs(root.path());
    let apps = dirs.data_home.join("applications");
    fs::create_dir_all(&apps)?;
    fs::write(apps.join("cresoedit.desktop"), ENTRY)?;
    assert_eq!(apply("cresoedit", LauncherIcon::Default, &dirs)?, 0);
    assert_eq!(fs::read_to_string(apps.join("cresoedit.desktop"))?, ENTRY);
    Ok(())
}

#[test]
fn undecodable_image_changes_nothing() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let dirs = dirs(root.path());
    let icon = LauncherIcon::Custom {
        id: "x",
        image: b"not an image",
    };
    assert!(apply("cresoedit", icon, &dirs).is_err());
    assert!(!dirs.data_home.join("applications").exists());
    Ok(())
}

#[test]
fn icon_rewritten_by_another_tool_becomes_the_new_original() {
    let data = Path::new(DATA);
    let ours = set_icon(ENTRY, "/data/creso-mist.png", data);
    // An AppImage update writes its own icon path but keeps unknown keys.
    let updated = ours.replace("Icon=/data/creso-mist.png", "Icon=/apps/new-icon");
    let again = set_icon(&updated, "/data/creso-mist.png", data);
    assert!(again.contains(&format!("{ORIGINAL_ICON_KEY}=/apps/new-icon")));
    let restored = restore_icon(&updated, data).unwrap_or_default();
    assert!(restored.contains("Icon=/apps/new-icon"));
    assert!(!restored.contains(ORIGINAL_ICON_KEY));
}

#[test]
fn restore_works_after_the_icon_folder_was_deleted() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let dirs = dirs(root.path());
    let apps = dirs.data_home.join("applications");
    fs::create_dir_all(&apps)?;
    fs::write(apps.join("cresoedit.desktop"), ENTRY)?;
    let image = png()?;
    apply(
        "cresoedit",
        LauncherIcon::Custom {
            id: "creso-sage",
            image: &image,
        },
        &dirs,
    )?;
    fs::remove_dir_all(&dirs.icon_dir)?;
    assert_eq!(apply("cresoedit", LauncherIcon::Default, &dirs)?, 1);
    assert_eq!(fs::read_to_string(apps.join("cresoedit.desktop"))?, ENTRY);
    Ok(())
}

#[test]
fn copy_of_a_removed_package_entry_is_deleted() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let dirs = dirs(root.path());
    let system_apps = root.path().join("usr/applications");
    fs::create_dir_all(&system_apps)?;
    fs::write(system_apps.join("cresoedit.desktop"), ENTRY)?;
    let image = png()?;
    let icon = LauncherIcon::Custom {
        id: "creso-sage",
        image: &image,
    };
    apply("cresoedit", icon, &dirs)?;
    fs::remove_file(system_apps.join("cresoedit.desktop"))?;
    assert_eq!(apply("cresoedit", icon, &dirs)?, 1);
    assert!(
        !dirs
            .data_home
            .join("applications/cresoedit.desktop")
            .exists()
    );
    Ok(())
}

#[test]
fn wm_class_with_trailing_space_matches() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let dirs = dirs(root.path());
    let apps = dirs.data_home.join("applications");
    fs::create_dir_all(&apps)?;
    let entry = apps.join("my-creso.desktop");
    fs::write(
        &entry,
        "[Desktop Entry]\nIcon=x\nStartupWMClass=cresoedit \n",
    )?;
    let image = png()?;
    apply(
        "cresoedit",
        LauncherIcon::Custom {
            id: "legacy",
            image: &image,
        },
        &dirs,
    )?;
    assert!(fs::read_to_string(&entry)?.contains("legacy.png"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn rewrite_keeps_permissions_and_skips_symlinks() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir()?;
    let dirs = dirs(root.path());
    let apps = dirs.data_home.join("applications");
    fs::create_dir_all(&apps)?;
    let entry = apps.join("cresoedit.desktop");
    fs::write(&entry, ENTRY)?;
    fs::set_permissions(&entry, fs::Permissions::from_mode(0o755))?;
    let managed = root.path().join("dotfiles.desktop");
    fs::write(&managed, ENTRY.replace("Name=CresoEdit", "Name=Dotfiles"))?;
    std::os::unix::fs::symlink(&managed, apps.join("dotfiles.desktop"))?;
    let image = png()?;
    apply(
        "cresoedit",
        LauncherIcon::Custom {
            id: "legacy",
            image: &image,
        },
        &dirs,
    )?;
    assert_eq!(fs::metadata(&entry)?.permissions().mode() & 0o777, 0o755);
    assert!(!fs::read_to_string(&managed)?.contains("legacy.png"));
    Ok(())
}
