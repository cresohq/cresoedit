//! What a call may do with projects, as set in **Settings → Remote**: make a saved one available
//! to paired devices, and create one in the folder the user chose.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::{fs, io};

use thiserror::Error;
use tracing::warn;

const LONGEST_NAME: usize = 60;
/// Names Windows keeps for devices, refused everywhere so a project can move between computers.
const RESERVED: &[&str] = &["con", "prn", "aux", "nul"];

/// The settings behind project changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectPolicy {
    /// Whether paired devices may change projects at all.
    pub allowed: bool,
    /// Folder for new projects, empty when none was chosen.
    pub folder: PathBuf,
}

/// Why a project change was refused. The agent of the call reads it.
#[derive(Debug, Error)]
pub enum ProjectProblem {
    /// The setting is off.
    #[error(
        "Not allowed. The user first has to turn on \"Let paired devices add projects\" in Settings → Remote on the computer."
    )]
    NotAllowed,
    /// No folder for new projects, or it is gone.
    #[error(
        "There is no folder for new projects. The user first has to choose one in Settings → Remote on the computer."
    )]
    NoFolder,
    /// The name is no plain folder name.
    #[error(
        "This name cannot be used. Use up to 60 letters, digits, spaces, `-`, `_`, or `.`, starting with a letter or digit."
    )]
    Name,
    /// Something with this name exists.
    #[error("A project or file with this name already exists there.")]
    Exists,
    /// The project is neither saved in CresoEdit nor in the folder for new projects.
    #[error("Only projects from live_list_projects can be made available.")]
    Unknown,
    /// The folder could not be created.
    #[error("The folder could not be created: {0}")]
    Create(#[from] io::Error),
}

/// Creates the project `name` with an empty Git repository and returns its folder.
///
/// # Errors
///
/// Returns why the change is refused or did not work.
pub fn create_project(policy: &ProjectPolicy, name: &str) -> Result<PathBuf, ProjectProblem> {
    if !policy.allowed {
        return Err(ProjectProblem::NotAllowed);
    }
    if policy.folder.as_os_str().is_empty() || !policy.folder.is_dir() {
        return Err(ProjectProblem::NoFolder);
    }
    let path = policy.folder.join(checked_name(name)?);
    // Fails for everything that is already there, links included.
    fs::create_dir(&path).map_err(|err| match err.kind() {
        io::ErrorKind::AlreadyExists => ProjectProblem::Exists,
        _ => ProjectProblem::Create(err),
    })?;
    init_git(&path);
    Ok(path.canonicalize()?)
}

/// The folder of the project at `path`, if it may be made available: one of the `saved`
/// projects or a folder directly in the one for new projects.
///
/// # Errors
///
/// Returns why the change is refused.
pub fn project_to_add(
    policy: &ProjectPolicy,
    path: &Path,
    saved: &[PathBuf],
) -> Result<PathBuf, ProjectProblem> {
    if !policy.allowed {
        return Err(ProjectProblem::NotAllowed);
    }
    let path = path.canonicalize().map_err(|_| ProjectProblem::Unknown)?;
    let is_saved = saved
        .iter()
        .any(|root| *root == path || root.canonicalize().is_ok_and(|root| root == path));
    let is_new = !policy.folder.as_os_str().is_empty()
        && path.parent().is_some()
        && path.parent() == policy.folder.canonicalize().ok().as_deref();
    if path.is_dir() && (is_saved || is_new) {
        Ok(path)
    } else {
        Err(ProjectProblem::Unknown)
    }
}

fn checked_name(name: &str) -> Result<&str, ProjectProblem> {
    let name = name.trim();
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let numbered_device = stem.len() == 4
        && (stem.starts_with("com") || stem.starts_with("lpt"))
        && stem.ends_with(|ch: char| ch.is_ascii_digit());
    let plain = name.starts_with(char::is_alphanumeric)
        && !name.ends_with('.')
        && name.chars().count() <= LONGEST_NAME
        && name
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, ' ' | '-' | '_' | '.'));
    if plain && !numbered_device && !RESERVED.contains(&stem.as_str()) {
        Ok(name)
    } else {
        Err(ProjectProblem::Name)
    }
}

/// A project without Git still works, so a failure is only logged.
fn init_git(path: &Path) {
    let mut command = creso_core::search_path::command("git");
    creso_core::child_env::sanitize(&mut command);
    creso_core::child_env::hide_console(&mut command);
    let made = command
        .args(["init", "--quiet"])
        .current_dir(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if !made.as_ref().is_ok_and(std::process::ExitStatus::success) {
        warn!(?made, "Could not create a Git repository for a new project");
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;
    use std::path::PathBuf;

    use super::{ProjectPolicy, ProjectProblem, checked_name, create_project, project_to_add};

    #[test]
    fn projects_are_created_only_in_the_chosen_folder() -> Result<(), Box<dyn Error>> {
        let home = tempfile::tempdir()?;
        let mut policy = ProjectPolicy::default();
        let refused = create_project(&policy, "app");
        assert!(matches!(refused, Err(ProjectProblem::NotAllowed)));
        policy.allowed = true;
        let refused = create_project(&policy, "app");
        assert!(matches!(refused, Err(ProjectProblem::NoFolder)));
        policy.folder = home.path().to_path_buf();
        for name in [
            "", "..", "../app", "a/b", "a\\b", ".git", "-rf", "nul", "COM1.x", "a.",
        ] {
            assert!(
                matches!(create_project(&policy, name), Err(ProjectProblem::Name)),
                "{name}"
            );
        }
        let path = create_project(&policy, " Wetter App ")?;
        assert_eq!(path, home.path().canonicalize()?.join("Wetter App"));
        assert!(path.join(".git").is_dir());
        let again = create_project(&policy, "Wetter App");
        assert!(matches!(again, Err(ProjectProblem::Exists)));
        assert!(checked_name("über-app_2.0").is_ok());
        Ok(())
    }

    #[test]
    fn only_known_projects_are_made_available() -> Result<(), Box<dyn Error>> {
        let home = tempfile::tempdir()?;
        let dir = |name: &str| -> std::io::Result<PathBuf> {
            let path = home.path().join(name);
            fs::create_dir_all(&path)?;
            path.canonicalize()
        };
        let (saved, new, other) = (dir("saved")?, dir("new/app")?, dir("other")?);
        let known = [saved.clone()];
        let mut policy = ProjectPolicy {
            allowed: false,
            folder: home.path().join("new"),
        };
        assert!(project_to_add(&policy, &saved, &known).is_err());
        policy.allowed = true;
        assert_eq!(project_to_add(&policy, &saved, &known)?, saved);
        assert_eq!(project_to_add(&policy, &new, &known)?, new);
        for path in [&other, &home.path().join("new"), &home.path().join("gone")] {
            assert!(project_to_add(&policy, path, &known).is_err(), "{path:?}");
        }
        Ok(())
    }
}
