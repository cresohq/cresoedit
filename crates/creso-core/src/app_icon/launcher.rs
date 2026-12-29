//! Linux: shows the picked app icon in the app launcher and the taskbar.
//!
//! Wayland gives an app no way to set its own taskbar icon: the shell looks up the desktop
//! entry for the app id and shows its `Icon=`. So CresoEdit saves the picked icon as a PNG in
//! its data folder and points `Icon=` at it, keeping the original value in
//! [`ORIGINAL_ICON_KEY`]. This includes the default icon: `AppImage` integrations extract the
//! icon once and never refresh it when the `AppImage` is replaced, so an entry in the user's
//! folder would keep an old icon forever. A desktop entry that only exists system-wide (`.deb`,
//! pacman) gets a copy in `~/.local/share/applications` marked with [`OVERRIDE_KEY`] for a picked
//! icon; with the default icon that copy is deleted again, since the package keeps its own
//! icon current.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

/// Key that keeps the desktop entry's own `Icon=` value while CresoEdit's icon is shown.
pub const ORIGINAL_ICON_KEY: &str = "X-CresoEdit-Original-Icon";
/// Key that marks a desktop entry CresoEdit copied from a system folder.
pub const OVERRIDE_KEY: &str = "X-CresoEdit-Icon-Override";
const MAIN_GROUP: &str = "[Desktop Entry]";

/// Folders the launcher icon is looked up and stored in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherDirs {
    /// `$XDG_DATA_HOME` (`~/.local/share`): the user's desktop entries live in `applications/`.
    pub data_home: PathBuf,
    /// `$XDG_DATA_DIRS`: system desktop entries, searched in order.
    pub data_dirs: Vec<PathBuf>,
    /// Where CresoEdit keeps the PNG that `Icon=` points at.
    pub icon_dir: PathBuf,
}

impl LauncherDirs {
    /// Folders from the XDG environment; `None` without a home folder and in a debug build: the
    /// desktop entries belong to the installed app, whose icon is in another data folder.
    #[must_use]
    pub fn from_env() -> Option<Self> {
        if cfg!(debug_assertions) {
            return None;
        }
        let data_home = env_path("XDG_DATA_HOME")
            .or_else(|| dirs::home_dir().map(|home| home.join(".local/share")))?;
        let data_dirs = std::env::var("XDG_DATA_DIRS")
            .ok()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| String::from("/usr/local/share:/usr/share"))
            .split(':')
            .filter(|dir| Path::new(dir).is_absolute())
            .map(PathBuf::from)
            .collect();
        Some(Self {
            data_home,
            data_dirs,
            icon_dir: crate::paths::app_data_dir().join("app-icon"),
        })
    }
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// The icon the launcher should show.
#[derive(Debug, Clone, Copy)]
pub enum LauncherIcon<'a> {
    /// The default icon, the one the packages install.
    Default {
        /// Icon id, used as the PNG file name.
        id: &'a str,
        /// Encoded image.
        image: &'a [u8],
    },
    /// A picked icon: its id and its image (any format the `image` crate reads).
    Custom {
        /// Icon id, used as the PNG file name.
        id: &'a str,
        /// Encoded image.
        image: &'a [u8],
    },
}

/// Serializes every write to the launcher entries.
static RUNNING: Mutex<()> = Mutex::new(());

fn lock_running() -> io::Result<MutexGuard<'static, ()>> {
    RUNNING
        .lock()
        .map_err(|_| io::Error::other("launcher icon lock poisoned"))
}

/// Points the desktop entries of `app_id` at `icon`. Returns how many entries changed.
///
/// Calls run one at a time, so quickly repeated picks cannot interleave their writes. To make
/// sure the newest of several picks wins, number them with [`LauncherRequests`] instead.
///
/// # Errors
/// Fails when the image cannot be decoded or a file cannot be read or written.
pub fn apply(app_id: &str, icon: LauncherIcon<'_>, dirs: &LauncherDirs) -> io::Result<usize> {
    let _running = lock_running()?;
    install_icon(app_id, icon, dirs)
}

/// Numbers launcher icon requests so the newest one wins, however late an older one runs.
///
/// The request number is checked while holding the write lock, so an older request that
/// resumes after a newer one finished cannot write its icon over the newer one.
#[derive(Debug, Default)]
pub struct LauncherRequests {
    latest: AtomicU64,
}

impl LauncherRequests {
    /// No request made yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            latest: AtomicU64::new(0),
        }
    }

    /// Starts a new request; every request made before it is now outdated.
    pub fn next(&self) -> u64 {
        self.latest.fetch_add(1, Ordering::SeqCst).wrapping_add(1)
    }

    /// Whether `request` is the newest one.
    #[must_use]
    pub fn is_latest(&self, request: u64) -> bool {
        self.latest.load(Ordering::SeqCst) == request
    }

    /// Like [`apply`], but only while `request` is the newest one: `Ok(None)` when a newer
    /// request was made, without touching any file.
    ///
    /// # Errors
    /// Fails when the image cannot be decoded or a file cannot be read or written.
    pub fn apply(
        &self,
        request: u64,
        app_id: &str,
        icon: LauncherIcon<'_>,
        dirs: &LauncherDirs,
    ) -> io::Result<Option<usize>> {
        let _running = lock_running()?;
        if !self.is_latest(request) {
            return Ok(None);
        }
        install_icon(app_id, icon, dirs).map(Some)
    }
}

fn install_icon(app_id: &str, icon: LauncherIcon<'_>, dirs: &LauncherDirs) -> io::Result<usize> {
    match icon {
        LauncherIcon::Default { id, image } => install(app_id, id, image, dirs, true),
        LauncherIcon::Custom { id, image } => install(app_id, id, image, dirs, false),
    }
}

fn install(
    app_id: &str,
    id: &str,
    image: &[u8],
    dirs: &LauncherDirs,
    is_default: bool,
) -> io::Result<usize> {
    let user_apps = dirs.data_home.join("applications");
    let user_entries = user_entries(app_id, &user_apps)?;
    let system = system_entry(app_id, dirs);
    let needs_copy = user_entries.is_empty() && system.is_some() && !is_default;
    let needs_png = needs_copy
        || user_entries
            .iter()
            .any(|(_, text)| !(is_default && has_key(text, OVERRIDE_KEY)));
    if !needs_png {
        // Nothing points at a saved icon: e.g. the default icon with only a package's entry.
        let mut changed = 0;
        for (path, _) in &user_entries {
            fs::remove_file(path)?;
            changed += 1;
        }
        remove_saved_icons(&dirs.icon_dir, None)?;
        return Ok(changed);
    }
    let png = write_png(id, image, &dirs.icon_dir)?;
    let icon = png.to_string_lossy();
    let mut changed = 0;
    for (path, text) in &user_entries {
        if !has_key(text, OVERRIDE_KEY) {
            let new = set_icon(text, &icon, &dirs.icon_dir);
            changed += usize::from(write_entry(path, text, &new)?);
            continue;
        }
        match &system {
            // Refresh the copy from the system entry, which a package update may have changed.
            Some(system) if !is_default => {
                let new = override_copy(system, &icon, &dirs.icon_dir);
                changed += usize::from(write_entry(path, text, &new)?);
            }
            // The default icon needs no copy, and a copy of a removed package must go.
            _ => {
                fs::remove_file(path)?;
                changed += 1;
            }
        }
    }
    if needs_copy && let Some(system) = system {
        fs::create_dir_all(&user_apps)?;
        let path = user_apps.join(format!("{app_id}.desktop"));
        let copy = override_copy(&system, &icon, &dirs.icon_dir);
        changed += usize::from(write_new_entry(&path, &copy)?);
    }
    Ok(changed)
}

/// Creates `path` with `text`, but never replaces anything already there. Discovery skips
/// entries it cannot read (invalid UTF-8, no permission, a dangling symlink), so such a path
/// may still exist: it and any symlink target stay untouched. `true` when written.
fn write_new_entry(path: &Path, text: &str) -> io::Result<bool> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(text.as_bytes())?;
    // Temporary files are private (0600); a desktop entry is normally world-readable.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o644))?;
    }
    match temp.persist_noclobber(path) {
        Ok(_) => Ok(true),
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
            tracing::info!(
                path = %path.display(),
                "app icon: unreadable desktop entry in the way, left alone"
            );
            Ok(false)
        }
        Err(error) => Err(error.error),
    }
}

/// Replaces an entry's text with `new` through a temporary file, keeping its permissions.
/// Symlinked entries (dotfile managers, read-only stores) are left alone. `true` when written.
fn write_entry(path: &Path, old: &str, new: &str) -> io::Result<bool> {
    if old == new {
        return Ok(false);
    }
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        tracing::info!(path = %path.display(), "app icon: desktop entry is a symlink, left alone");
        return Ok(false);
    }
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(new.as_bytes())?;
    fs::set_permissions(temp.path(), meta.permissions())?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(true)
}

/// Saves `image` as `<icon_dir>/<id>.png` and removes icons saved earlier.
fn write_png(id: &str, image: &[u8], icon_dir: &Path) -> io::Result<PathBuf> {
    let (decoded, _) =
        crate::decode_image(image, image::Limits::default()).map_err(io::Error::other)?;
    fs::create_dir_all(icon_dir)?;
    let path = icon_dir.join(format!("{id}.png"));
    decoded
        .save_with_format(&path, image::ImageFormat::Png)
        .map_err(io::Error::other)?;
    remove_saved_icons(icon_dir, Some(&path))?;
    Ok(path)
}

fn remove_saved_icons(icon_dir: &Path, keep: Option<&Path>) -> io::Result<()> {
    let entries = match fs::read_dir(icon_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let path = entry?.path();
        if is_png(&path) && Some(path.as_path()) != keep {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

fn is_png(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "png")
}

/// Desktop entries in the user's folder that launch `app_id`: `<app_id>.desktop`, or any
/// entry whose `StartupWMClass` is the app id (`AppImage` integrations pick their own names).
fn user_entries(app_id: &str, user_apps: &Path) -> io::Result<Vec<(PathBuf, String)>> {
    let entries = match fs::read_dir(user_apps) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let own_name = format!("{app_id}.desktop");
    let mut found = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_none_or(|ext| ext != "desktop") || !path.is_file() {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let named = path.file_name().is_some_and(|name| *name == *own_name);
        if named || value(&text, "StartupWMClass").map(str::trim_end) == Some(app_id) {
            found.push((path, text));
        }
    }
    found.sort();
    Ok(found)
}

fn system_entry(app_id: &str, dirs: &LauncherDirs) -> Option<String> {
    dirs.data_dirs
        .iter()
        .map(|dir| dir.join("applications").join(format!("{app_id}.desktop")))
        .find_map(|path| fs::read_to_string(path).ok())
}

fn override_copy(system: &str, icon: &str, icon_dir: &Path) -> String {
    set_key(
        &set_icon(system, icon, icon_dir),
        OVERRIDE_KEY,
        Some("true"),
    )
}

/// Points `Icon=` at `icon`, keeping the entry's own value in [`ORIGINAL_ICON_KEY`].
///
/// An `Icon=` outside `icon_dir` is the entry's own: when a tool rewrote it (an `AppImage`
/// update, say), that newer value replaces the stored original.
#[must_use]
pub fn set_icon(text: &str, icon: &str, icon_dir: &Path) -> String {
    let current = value(text, "Icon");
    let keep_stored = value(text, ORIGINAL_ICON_KEY).is_some()
        && current.is_some_and(|current| is_ours(current, icon_dir));
    let text = if keep_stored {
        text.to_owned()
    } else {
        set_key(text, ORIGINAL_ICON_KEY, Some(current.unwrap_or_default()))
    };
    set_key(&text, "Icon", Some(icon))
}

fn is_ours(icon: &str, icon_dir: &Path) -> bool {
    Path::new(icon).starts_with(icon_dir)
}

fn has_key(text: &str, key: &str) -> bool {
    value(text, key).is_some()
}

/// Value of `key` in the `[Desktop Entry]` group.
fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    main_group_lines(text).find_map(|line| key_value(line, key))
}

fn key_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let (name, value) = line.split_once('=')?;
    (name.trim_end() == key).then(|| value.trim_start())
}

fn main_group_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .skip_while(|line| line.trim() != MAIN_GROUP)
        .skip(1)
        .take_while(|line| !line.trim_start().starts_with('['))
}

/// Sets (`Some`) or removes (`None`) `key` in the `[Desktop Entry]` group; other groups and
/// lines stay as they are. A new key goes right after the group header.
fn set_key(text: &str, key: &str, new_value: Option<&str>) -> String {
    let mut out = Vec::new();
    let mut in_main = false;
    let mut done = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_main = trimmed == MAIN_GROUP;
            out.push(line.to_owned());
            if in_main && !done && !main_group_has(text, key) {
                push_new(&mut out, key, new_value, &mut done);
            }
            continue;
        }
        if in_main && key_value(line, key).is_some() {
            if !done {
                push_new(&mut out, key, new_value, &mut done);
            }
            continue;
        }
        out.push(line.to_owned());
    }
    let mut joined = out.join("\n");
    if text.ends_with('\n') || text.is_empty() {
        joined.push('\n');
    }
    joined
}

fn main_group_has(text: &str, key: &str) -> bool {
    main_group_lines(text).any(|line| key_value(line, key).is_some())
}

fn push_new(out: &mut Vec<String>, key: &str, new_value: Option<&str>, done: &mut bool) {
    if let Some(value) = new_value {
        out.push(format!("{key}={value}"));
    }
    *done = true;
}

#[cfg(test)]
mod tests;
