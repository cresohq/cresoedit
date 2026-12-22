//! Folder paths as project lists show them.

use std::path::{MAIN_SEPARATOR, Path, PathBuf};

/// `path` for project lists: `~` for the home folder, and no Windows verbatim prefix (`\\?\`).
pub(crate) fn compact_home_path(path: &Path) -> String {
    compact_in(path, dirs::home_dir().as_deref())
}

fn compact_in(path: &Path, home: Option<&Path>) -> String {
    let text = creso_ssh::path::plain(path);
    let plain = PathBuf::from(&text);
    match home.and_then(|home| plain.strip_prefix(home).ok()) {
        Some(rel) if rel.as_os_str().is_empty() => "~".to_owned(),
        Some(rel) => format!("~{MAIN_SEPARATOR}{}", rel.display()),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn the_home_folder_becomes_a_tilde() {
        let home = Some(Path::new("/home/me"));
        assert_eq!(compact_in(Path::new("/home/me/src/app"), home), "~/src/app");
        assert_eq!(compact_in(Path::new("/home/me"), home), "~");
        assert_eq!(
            compact_in(Path::new("/home/mel/app"), home),
            "/home/mel/app"
        );
        assert_eq!(compact_in(Path::new("/srv/app"), None), "/srv/app");
        assert_eq!(
            compact_in(Path::new("ssh://devbox/home/me/app"), home),
            "ssh://devbox/home/me/app"
        );
    }

    #[cfg(windows)]
    #[test]
    fn canonical_windows_paths_lose_their_prefix() {
        let home = Some(Path::new(r"C:\Users\me"));
        assert_eq!(
            compact_in(Path::new(r"\\?\C:\Users\me\my app"), home),
            r"~\my app"
        );
        assert_eq!(compact_in(Path::new(r"\\?\D:\src"), home), r"D:\src");
    }
}
