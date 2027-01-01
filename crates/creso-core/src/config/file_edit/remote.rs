//! Turns the Remote Companion on or off in `config.toml` and changes nothing else in the file.

use std::path::Path;

use toml_edit::{DocumentMut, Item};

use super::{invalid, read_text, section, set, start_file};
use crate::AppConfig;
use crate::remote_settings::RemoteAccessConfig;
use crate::{CoreError, atomic_write, with_settings_lock};

/// Turns the Remote Companion on or off in the `config.toml` at `path`, also for the time no
/// `CresoEdit` is open. Returns the settings of the Companion from then on.
///
/// Blocking I/O. An unusable file stays as it is.
///
/// # Errors
///
/// Returns [`CoreError`] when the file cannot be read, understood, or written.
pub fn turn_remote_access(path: &Path, on: bool) -> Result<RemoteAccessConfig, CoreError> {
    with_settings_lock(path, || {
        let text = read_text(path)?;
        let loaded = AppConfig::load_checked(path)?;
        let mut remote = loaded.config.remote;
        let mut document: DocumentMut = text.parse().map_err(|err| invalid(&err))?;
        let table = section(&mut document, "remote")?;
        let mut changed = false;
        for key in ["enabled", "stay_reachable"] {
            // Missing means off. A value that is neither is replaced.
            let is_on = table.get(key).map_or(Some(false), Item::as_bool);
            if is_on != Some(on) {
                set(table, key, on.into());
                changed = true;
            }
        }
        if changed {
            if loaded.first_start {
                start_file(&mut document)?;
            }
            atomic_write(path, document.to_string().as_bytes())?;
        }
        (remote.enabled, remote.stay_reachable) = (on, on);
        Ok(remote)
    })
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use super::*;

    type TestResult = Result<(), Box<dyn Error>>;

    const MINE: &str = r#"# my settings
theme_id = "creso-paper" # bright
from_the_future = { a = 1 }

[remote]
port = 5000 # behind nginx
enabled = false # for now
newer = "x"

[git]
# nothing here
"#;

    #[test]
    fn only_the_two_switches_change() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.toml");
        fs::write(&path, MINE)?;
        let remote = turn_remote_access(&path, true)?;
        assert!(remote.enabled && remote.stay_reachable && remote.port == 5000);
        assert_eq!(AppConfig::load_checked(&path)?.config.remote, remote);
        let on = MINE
            .replace("enabled = false", "enabled = true")
            .replace("newer = \"x\"\n", "newer = \"x\"\nstay_reachable = true\n");
        assert_eq!(fs::read_to_string(&path)?, on);

        let remote = turn_remote_access(&path, false)?;
        assert!(!remote.enabled && !remote.stay_reachable);
        assert_eq!(AppConfig::load_checked(&path)?.config.remote, remote);
        assert_eq!(
            fs::read_to_string(&path)?,
            on.replace("enabled = true", "enabled = false")
                .replace("stay_reachable = true", "stay_reachable = false")
        );
        Ok(())
    }

    #[test]
    fn other_forms_of_the_file_work_or_stay_untouched() -> TestResult {
        for (text, works) in [
            ("", true),
            ("remote = { port = 5000 }\n", true),
            ("[remote]\nenabled = \"yes\"\n", true),
            ("remote = 7\n", false),
            ("enabled = = 1", false),
            ("schema_version = 99\n", false),
        ] {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("cresoedit/config.toml");
            if !text.is_empty() {
                fs::create_dir_all(dir.path().join("cresoedit"))?;
                fs::write(&path, text)?;
            }
            // Turning off what was never on writes nothing.
            if text.is_empty() {
                turn_remote_access(&path, false)?;
                assert!(!path.exists());
            }
            let turned = turn_remote_access(&path, true);
            assert_eq!(turned.is_ok(), works, "{text}");
            if let Ok(remote) = turned {
                let loaded = AppConfig::load_checked(&path)?;
                assert_eq!(loaded.notice, None, "{text}");
                assert_eq!(loaded.config.remote, remote, "{text}");
            } else {
                assert_eq!(fs::read_to_string(&path)?, text);
            }
        }
        Ok(())
    }
}
