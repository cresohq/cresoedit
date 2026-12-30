//! Values and folders that tests of several modules set up the same way.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use crate::{ApprovalMode, ProviderId, SessionAccess, SessionLaunchSpec};

/// A plain new chat of `provider` on `binary` in `cwd`: no account, no saved choices, asks before
/// it acts.
pub(crate) fn launch_spec(
    provider: ProviderId,
    binary: impl Into<PathBuf>,
    cwd: impl Into<PathBuf>,
) -> SessionLaunchSpec {
    SessionLaunchSpec {
        provider,
        binary: binary.into(),
        profile: None,
        cwd: cwd.into(),
        resume_remote_id: None,
        initial_model: None,
        initial_config: BTreeMap::new(),
        approval_mode: ApprovalMode::Ask,
        codex_network_access: true,
        oneshot_text: false,
        access: SessionAccess::Interactive,
        extra_env: Vec::new(),
        restore_cwd: None,
        mcp_servers: Vec::new(),
        system_instructions: None,
        prompt_suggestions: false,
    }
}

/// The environment that keeps a chat from reading account usage.
pub(crate) fn no_quota_probe() -> Vec<(String, String)> {
    vec![(
        String::from(crate::quota::DISABLE_QUOTA_PROBE_ENV),
        String::from("1"),
    )]
}

/// Empty folders an adapter is installed into, removed when dropped.
pub(crate) struct InstallDirs {
    root: TempDir,
    /// Holds the installed adapters.
    pub(crate) share: PathBuf,
    /// Holds the links to their programs.
    pub(crate) bin: PathBuf,
}

impl InstallDirs {
    pub(crate) fn new() -> io::Result<Self> {
        let root = tempfile::tempdir()?;
        let share = root.path().join("share");
        let bin = root.path().join("bin");
        std::fs::create_dir_all(&share)?;
        std::fs::create_dir_all(&bin)?;
        Ok(Self { root, share, bin })
    }

    /// The folder around both, for other files of a test.
    pub(crate) fn root(&self) -> &Path {
        self.root.path()
    }
}

/// Sorted names of the entries in `dir`.
pub(crate) fn dir_entry_names(dir: &Path) -> io::Result<Vec<String>> {
    let mut names = std::fs::read_dir(dir)?
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<Vec<_>>>()?;
    names.sort();
    Ok(names)
}
