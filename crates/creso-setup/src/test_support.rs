//! Fakes for the unit tests: a setup program built in memory, a shell, and a registry that fails
//! on request.

use std::cell::{Cell, RefCell};
use std::fs;
use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};

use zip::write::SimpleFileOptions;

use crate::registry::{FileRegistry, Registry, Value};
use crate::{InstallOptions, Installed, Locations, Payload, SetupError, Shell, install};

/// Bytes standing in for the setup program in front of the package.
pub(crate) const STUB: &[u8] = b"MZ fake setup program\0\x01\x02";

/// Writes `setup.exe` into `dir`: [`STUB`] followed by a zip of `files` below `CresoEdit/`.
pub(crate) fn setup_exe(
    dir: &Path,
    name: &str,
    files: &[(&str, &str)],
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (file, text) in files {
        zip.start_file(format!("CresoEdit/{file}"), SimpleFileOptions::default())?;
        zip.write_all(text.as_bytes())?;
    }
    let archive = zip.finish()?.into_inner();
    let path = dir.join(name);
    fs::write(&path, [STUB, &archive].concat())?;
    Ok(path)
}

/// Options that install `version` below `root` without any opt-in.
pub(crate) fn options(root: &Path, version: &str) -> InstallOptions {
    InstallOptions {
        locations: Locations::sandbox(root),
        version: version.to_owned(),
        explorer: None,
        path: None,
        allow_downgrade: false,
    }
}

/// The registry of the installation below `root`.
pub(crate) fn registry(root: &Path) -> Result<FileRegistry, SetupError> {
    FileRegistry::open(&root.join("registry.json"))
}

/// Runs the setup of `version` with [`options`].
pub(crate) fn run_setup(
    root: &Path,
    version: &str,
    shell: &FakeShell,
) -> Result<Installed, Box<dyn std::error::Error>> {
    let files = [("cresoedit.exe", version), ("bin/cresoedit.exe", version)];
    let exe = setup_exe(root, &format!("setup-{version}.exe"), &files)?;
    Ok(install(
        &mut Payload::open(&exe)?,
        &options(root, version),
        &mut registry(root)?,
        shell,
    )?)
}

/// A shell that writes the shortcut as a text file and reports chosen files as in use.
#[derive(Debug, Default)]
pub(crate) struct FakeShell {
    pub(crate) busy: RefCell<Vec<PathBuf>>,
    pub(crate) fail_shortcut: Cell<bool>,
    /// With `hold`, failing the shortcut first opens its target and keeps it open (a viewer
    /// opening the new program in the middle of setup).
    pub(crate) hold: Cell<bool>,
    pub(crate) held: RefCell<Option<fs::File>>,
    /// Programs `start` was asked to run; with `fail_start` it refuses.
    pub(crate) started: RefCell<Vec<PathBuf>>,
    pub(crate) fail_start: Cell<bool>,
}

impl Shell for FakeShell {
    fn create_shortcut(
        &self,
        link: &Path,
        target: &Path,
        _working_dir: &Path,
    ) -> Result<(), SetupError> {
        if self.fail_shortcut.get() {
            if self.hold.get() {
                *self.held.borrow_mut() = fs::File::open(target).ok();
            }
            return Err(SetupError::Shortcut("refused by the test".into()));
        }
        if let Some(parent) = link.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| SetupError::io("Could not create", parent, err))?;
        }
        fs::write(link, target.display().to_string())
            .map_err(|err| SetupError::io("Could not write", link, err))
    }

    fn shortcut_target(&self, link: &Path) -> Option<PathBuf> {
        fs::read_to_string(link).ok().map(PathBuf::from)
    }

    fn in_use(&self, file: &Path) -> bool {
        self.busy.borrow().iter().any(|busy| busy == file)
    }

    fn start(&self, program: &Path) -> std::io::Result<()> {
        if self.fail_start.get() {
            return Err(std::io::Error::other("refused by the test"));
        }
        self.started.borrow_mut().push(program.to_path_buf());
        Ok(())
    }

    fn open_shortcut(&self, link: &Path) -> std::io::Result<()> {
        self.start(link)
    }
}

/// A [`FileRegistry`] whose `fail_at`-th `set` call fails (counting from 1); later ones work again, as a rollback needs.
#[derive(Debug)]
pub(crate) struct FlakyRegistry {
    pub(crate) inner: FileRegistry,
    pub(crate) sets: usize,
    pub(crate) fail_at: Option<usize>,
}

impl Registry for FlakyRegistry {
    fn get(&self, key: &str, name: &str) -> Result<Option<Value>, SetupError> {
        self.inner.get(key, name)
    }

    fn set(&mut self, key: &str, name: &str, value: &Value) -> Result<(), SetupError> {
        self.sets += 1;
        if self.fail_at == Some(self.sets) {
            return Err(SetupError::Registry("refused by the test".into()));
        }
        self.inner.set(key, name, value)
    }

    fn delete_value(&mut self, key: &str, name: &str) -> Result<(), SetupError> {
        self.inner.delete_value(key, name)
    }

    fn key_exists(&self, key: &str) -> Result<bool, SetupError> {
        self.inner.key_exists(key)
    }

    fn delete_empty_key(&mut self, key: &str) -> Result<(), SetupError> {
        self.inner.delete_empty_key(key)
    }
}
