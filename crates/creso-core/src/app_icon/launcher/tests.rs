use super::{
    LauncherDirs, LauncherIcon, LauncherRequests, ORIGINAL_ICON_KEY, OVERRIDE_KEY, apply, set_icon,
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

fn sand(image: &[u8]) -> LauncherIcon<'_> {
    LauncherIcon::Default {
        id: "creso-sand",
        image,
    }
}

#[test]
fn set_icon_keeps_the_first_original() {
    let data = Path::new(DATA);
    let changed = set_icon(ENTRY, "/data/creso-forest.png", data);
    assert!(changed.contains("Icon=/data/creso-forest.png\n"));
    assert!(changed.contains(&format!("{ORIGINAL_ICON_KEY}=cresoedit\n")));
    assert!(changed.contains("[Desktop Action new-window]\nName=New Window\nIcon=other\n"));
    let again = set_icon(&changed, "/data/legacy.png", data);
    assert!(again.contains(&format!("{ORIGINAL_ICON_KEY}=cresoedit\n")));
    assert_eq!(again.matches(ORIGINAL_ICON_KEY).count(), 1);
    let bare = set_icon("[Desktop Entry]\nName=CresoEdit\n", "/data/x.png", data);
    assert!(bare.contains("Icon=/data/x.png"));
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

    // The default icon replaces the stale icon an AppImage integration extracted once.
    assert_eq!(apply("cresoedit", sand(&image), &dirs)?, 1);
    let sand_path = dirs.icon_dir.join("creso-sand.png");
    assert!(fs::read_to_string(&appimage)?.contains(&format!("Icon={}\n", sand_path.display())));
    assert!(fs::read_to_string(&appimage)?.contains("X-CresoEdit-Original-Icon=/home/u/AppImages"));
    assert_eq!(fs::read_dir(&dirs.icon_dir)?.count(), 1);
    Ok(())
}

#[test]
fn system_entry_gets_a_user_copy_that_the_default_icon_deletes() -> Result<(), Box<dyn Error>> {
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

    assert_eq!(apply("cresoedit", sand(&image), &dirs)?, 1);
    assert!(!copy.exists());
    assert!(system_apps.join("cresoedit.desktop").is_file());
    assert!(!dirs.icon_dir.join("creso-sand.png").exists());
    Ok(())
}

#[test]
fn default_icon_with_only_a_package_entry_writes_nothing() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let dirs = dirs(root.path());
    let system_apps = root.path().join("usr/applications");
    fs::create_dir_all(&system_apps)?;
    fs::write(system_apps.join("cresoedit.desktop"), ENTRY)?;
    let image = png()?;
    assert_eq!(apply("cresoedit", sand(&image), &dirs)?, 0);
    assert!(!dirs.data_home.exists());
    assert!(!dirs.icon_dir.exists());
    Ok(())
}

#[test]
fn undecodable_image_changes_nothing() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let dirs = dirs(root.path());
    let apps = dirs.data_home.join("applications");
    fs::create_dir_all(&apps)?;
    fs::write(apps.join("cresoedit.desktop"), ENTRY)?;
    let icon = LauncherIcon::Custom {
        id: "x",
        image: b"not an image",
    };
    assert!(apply("cresoedit", icon, &dirs).is_err());
    assert_eq!(fs::read_to_string(apps.join("cresoedit.desktop"))?, ENTRY);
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
}

#[test]
fn deleted_icon_folder_is_written_again() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let dirs = dirs(root.path());
    let apps = dirs.data_home.join("applications");
    fs::create_dir_all(&apps)?;
    fs::write(apps.join("cresoedit.desktop"), ENTRY)?;
    let image = png()?;
    apply("cresoedit", sand(&image), &dirs)?;
    fs::remove_dir_all(&dirs.icon_dir)?;
    apply("cresoedit", sand(&image), &dirs)?;
    assert!(dirs.icon_dir.join("creso-sand.png").is_file());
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

fn custom(image: &[u8]) -> LauncherIcon<'_> {
    LauncherIcon::Custom {
        id: "creso-mist",
        image,
    }
}

/// A user's folder with a package entry beside it; returns the user entry's path.
fn with_package_entry(
    dirs: &LauncherDirs,
    root: &Path,
) -> Result<std::path::PathBuf, Box<dyn Error>> {
    let system_apps = root.join("usr/applications");
    fs::create_dir_all(&system_apps)?;
    fs::write(system_apps.join("cresoedit.desktop"), ENTRY)?;
    let apps = dirs.data_home.join("applications");
    fs::create_dir_all(&apps)?;
    Ok(apps.join("cresoedit.desktop"))
}

#[test]
fn unreadable_user_entry_is_not_overwritten() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let dirs = dirs(root.path());
    let entry = with_package_entry(&dirs, root.path())?;
    let malformed = b"[Desktop Entry]\nName=\xff\xfe\nIcon=mine\n";
    fs::write(&entry, malformed)?;
    let image = png()?;
    assert_eq!(apply("cresoedit", custom(&image), &dirs)?, 0);
    assert_eq!(fs::read(&entry)?, malformed);
    assert_eq!(
        fs::read_dir(entry.with_file_name(""))?.count(),
        1,
        "no temp file left"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn dangling_symlink_and_its_target_stay_untouched() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let dirs = dirs(root.path());
    let entry = with_package_entry(&dirs, root.path())?;
    let target = root.path().join("dotfiles/cresoedit.desktop");
    std::os::unix::fs::symlink(&target, &entry)?;
    let image = png()?;
    assert_eq!(apply("cresoedit", custom(&image), &dirs)?, 0);
    assert_eq!(fs::read_link(&entry)?, target);
    assert!(!target.exists(), "the symlink target is not created");
    Ok(())
}

#[cfg(unix)]
#[test]
fn new_copy_is_world_readable() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir()?;
    let dirs = dirs(root.path());
    let entry = with_package_entry(&dirs, root.path())?;
    let image = png()?;
    assert_eq!(apply("cresoedit", custom(&image), &dirs)?, 1);
    assert_eq!(fs::metadata(&entry)?.permissions().mode() & 0o777, 0o644);
    Ok(())
}

#[test]
fn older_request_that_runs_last_does_not_win() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let dirs = dirs(root.path());
    let apps = dirs.data_home.join("applications");
    fs::create_dir_all(&apps)?;
    let entry = apps.join("cresoedit.desktop");
    fs::write(&entry, ENTRY)?;
    let image = png()?;
    let forest = LauncherIcon::Custom {
        id: "creso-forest",
        image: &image,
    };
    let legacy = LauncherIcon::Custom {
        id: "legacy",
        image: &image,
    };

    let requests = LauncherRequests::new();
    let older = requests.next();
    let newer = requests.next();
    assert!(!requests.is_latest(older));
    assert!(requests.is_latest(newer));
    // The newer pick finishes first, then the older worker resumes.
    assert_eq!(requests.apply(newer, "cresoedit", forest, &dirs)?, Some(1));
    assert_eq!(requests.apply(older, "cresoedit", legacy, &dirs)?, None);

    let forest_png = dirs.icon_dir.join("creso-forest.png");
    assert!(forest_png.is_file(), "the newer icon stays saved");
    assert!(!dirs.icon_dir.join("legacy.png").exists());
    let text = fs::read_to_string(&entry)?;
    assert!(text.contains(&format!("Icon={}\n", forest_png.display())));
    Ok(())
}

/// A debug build once pointed the installed app's entry at its own data folder and stored the
/// installed app's icon as the original.
#[cfg(debug_assertions)]
#[test]
fn a_debug_build_leaves_the_desktop_entries_alone() {
    assert_eq!(LauncherDirs::from_env(), None);
}
