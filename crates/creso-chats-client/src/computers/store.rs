//! The computers the user added. The list is a file of the program; the tokens are private files
//! next to the other secrets.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use creso_core::private_file;
use serde::{Deserialize, Serialize};

use super::{Address, Token};

const FORMAT: u32 = 1;
const TOKEN_FILE: &str = "token";

/// A computer of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedComputer {
    /// Names it in this program, also in the paths of its projects.
    pub id: String,
    /// What the user calls it.
    pub name: String,
    pub address: Address,
}

/// Folded sections in the Projects sidebar, shared by all windows.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folds {
    pub local: bool,
    pub remote: BTreeSet<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct File {
    format: u32,
    computers: Vec<SavedComputer>,
    #[serde(default)]
    folds: Folds,
}

/// Why the list or a token could not be read or saved.
#[derive(Debug, thiserror::Error)]
pub enum StoreFailure {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("the list of computers is damaged: {0}")]
    Damaged(#[from] serde_json::Error),
    #[error("the list of computers is from a newer version of CresoEdit")]
    Newer,
    #[error("this system has no folder for settings")]
    NoFolder,
}

/// Where the list and the tokens are. Everything here touches the disk.
#[derive(Debug, Clone)]
pub struct ComputerStore {
    list: PathBuf,
    tokens: PathBuf,
}

impl ComputerStore {
    /// The store of the user.
    ///
    /// # Errors
    /// When the system has no folder for settings.
    pub fn of_user() -> Result<Self, StoreFailure> {
        let config = creso_core::paths::config_base().ok_or(StoreFailure::NoFolder)?;
        Ok(Self::new(
            creso_core::paths::computers_path(),
            &config.join("cresoedit"),
        ))
    }

    /// A store with its list in `list`, and with the tokens in the settings folder `config`.
    #[must_use]
    pub fn new(list: PathBuf, config: &Path) -> Self {
        Self {
            list,
            tokens: config.join("computer-credentials"),
        }
    }

    /// Reads the list. Without one there are no computers.
    ///
    /// # Errors
    /// When it cannot be read. It must not be saved over then.
    pub fn load(&self) -> Result<(Vec<SavedComputer>, Folds), StoreFailure> {
        #[derive(Deserialize)]
        struct Format {
            format: u32,
        }
        let Some(text) = private_file::read(&self.list)? else {
            return Ok(Default::default());
        };
        if serde_json::from_str::<Format>(&text)?.format > FORMAT {
            return Err(StoreFailure::Newer);
        }
        let file: File = serde_json::from_str(&text)?;
        Ok((
            file.computers.into_iter().filter(is_named).collect(),
            file.folds,
        ))
    }

    /// Saves the list.
    ///
    /// # Errors
    /// When it cannot be written; the old one stays then.
    pub fn save(&self, computers: &[SavedComputer], folds: &Folds) -> Result<(), StoreFailure> {
        let file = File {
            format: FORMAT,
            computers: computers.to_vec(),
            folds: folds.clone(),
        };
        let text = serde_json::to_vec_pretty(&file)?;
        if let Some(folder) = self.list.parent() {
            create_folder(folder)?;
        }
        Ok(creso_core::sharing::replace(&self.list, &text)?)
    }

    fn folder(&self, id: &str) -> PathBuf {
        self.tokens.join(id)
    }

    /// The token for the computer `id`. `None` when there is none.
    ///
    /// # Errors
    /// When it cannot be read.
    pub fn token(&self, id: &str) -> io::Result<Option<Token>> {
        let token = private_file::read(&self.folder(id).join(TOKEN_FILE))?;
        Ok(token.and_then(|token| Token::new(&token)))
    }

    /// Keeps the token for the computer `id`.
    ///
    /// # Errors
    /// When it cannot be written.
    pub fn keep_token(&self, id: &str, token: &Token) -> io::Result<()> {
        private_file::create_private_dir(&self.tokens)?;
        private_file::write(&self.folder(id), TOKEN_FILE, token.expose().as_bytes())
    }

    /// Deletes the token for the computer `id`.
    ///
    /// # Errors
    /// When it is there and cannot be deleted.
    pub fn forget_token(&self, id: &str) -> io::Result<()> {
        let folder = self.folder(id);
        private_file::remove(&folder.join(TOKEN_FILE))?;
        match remove_folder(&folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn create_folder(folder: &Path) -> io::Result<()> {
    std::fs::create_dir_all(folder)
}

#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn remove_folder(folder: &Path) -> io::Result<()> {
    std::fs::remove_dir(folder)
}

/// Ids are part of paths, so nothing else may be in them.
fn is_named(computer: &SavedComputer) -> bool {
    !computer.id.is_empty() && computer.id.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// An id no computer of `computers` has.
#[must_use]
pub(super) fn new_id(computers: &[SavedComputer]) -> String {
    let taken = |id: &str| computers.iter().any(|computer| computer.id == id);
    loop {
        let id = super::line::unique_name();
        let start = id.len().saturating_sub(10);
        let id = id.get(start..).unwrap_or(&id).to_owned();
        if !taken(&id) {
            return id;
        }
    }
}

impl SavedComputer {
    /// A computer that is not in `computers` yet.
    #[must_use]
    pub fn new(name: String, address: Address, computers: &[Self]) -> Self {
        Self {
            id: new_id(computers),
            name,
            address,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::PairingLink;
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn store() -> Result<(ComputerStore, tempfile::TempDir), io::Error> {
        let folder = tempfile::tempdir()?;
        let list = folder.path().join("state/computers.json");
        let store = ComputerStore::new(list, &folder.path().join("config"));
        Ok((store, folder))
    }

    #[test]
    fn the_list_comes_back_and_never_has_the_token() -> TestResult {
        let (store, _folder) = store()?;
        assert_eq!(store.load()?.0, []);
        let address = PairingLink::read("desk:1")?.address;
        let first = SavedComputer::new("Desk".into(), address.clone(), &[]);
        let second = SavedComputer::new("Desk".into(), address, std::slice::from_ref(&first));
        assert_ne!(first.id, second.id);
        let token = Token::new("secret-token").ok_or("no token")?;
        store.keep_token(&first.id, &token)?;
        let folds = Folds {
            local: true,
            remote: BTreeSet::from([second.id.clone()]),
        };
        let list = vec![first.clone(), second.clone()];
        store.save(&list, &folds)?;
        assert_eq!(store.load()?, (list, folds));
        assert!(!std::fs::read_to_string(&store.list)?.contains("secret-token"));

        assert_eq!(store.token(&first.id)?, Some(token));
        assert_eq!(store.token(&second.id)?, None);
        store.forget_token(&first.id)?;
        store.forget_token(&first.id)?;
        assert_eq!(store.token(&first.id)?, None);
        Ok(())
    }

    #[test]
    fn a_list_that_is_not_understood_is_an_error() -> TestResult {
        let (store, _folder) = store()?;
        store.save(&[], &Folds::default())?;
        std::fs::write(&store.list, r#"{"format": 2, "machines": {}}"#)?;
        assert!(matches!(store.load(), Err(StoreFailure::Newer)));
        std::fs::write(&store.list, "{")?;
        assert!(matches!(store.load(), Err(StoreFailure::Damaged(_))));
        // An id must not lead out of the folder of the tokens.
        let stranger = r#"{"id": "../x", "name": "x", "address": "http://desk"}"#;
        let list = format!(r#"{{"format": 1, "computers": [{stranger}]}}"#);
        std::fs::write(&store.list, list)?;
        assert_eq!(store.load()?, (vec![], Folds::default()));
        Ok(())
    }
}
