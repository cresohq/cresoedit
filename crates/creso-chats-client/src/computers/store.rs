//! The computers the user added. The list is a file of the program; the tokens are private files
//! next to the other secrets.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use creso_core::private_file;
use creso_remote::IntroductionDto;
use serde::{Deserialize, Serialize};

use super::{Address, Removed, Token};

const FORMAT: u32 = 1;
const TOKEN_FILE: &str = "token";
const WAITING_FILE: &str = "waiting.json";

/// A computer of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedComputer {
    /// Names it in this program, also in the paths of its projects.
    pub id: String,
    /// What the user calls it.
    pub name: String,
    pub address: Address,
    /// What it calls itself in every program. Unknown for one that was added by an older version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_id: Option<String>,
    /// Whether it lets this computer bring phones along.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub introduces: bool,
    /// Counts up with every new token, so that whoever is connected takes the new one.
    #[serde(default)]
    pub pairings: u32,
    /// When it was paired last, in Unix time. Earlier versions did not write it down.
    #[serde(default, skip_serializing_if = "is_unknown")]
    pub paired_at_secs: u64,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde wants a reference")]
const fn is_unknown(at: &u64) -> bool {
    *at == 0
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
    #[serde(flatten)]
    saved: Saved,
}

/// Everything in the list.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub computers: Vec<SavedComputer>,
    #[serde(default)]
    pub folds: Folds,
    /// The computers the user removed: they are not added again by themselves.
    #[serde(default, skip_serializing_if = "Removed::is_empty")]
    pub removed: Removed,
}

/// A computer that lets this one in but did not answer yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingOffer {
    pub offer: IntroductionDto,
    /// Unix time. The ticket is over then.
    pub until_secs: u64,
    /// When the user scanned the code that led to it, in Unix time.
    #[serde(default)]
    pub scanned_at_secs: u64,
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
    pub fn load(&self) -> Result<Saved, StoreFailure> {
        #[derive(Deserialize)]
        struct Format {
            format: u32,
        }
        let Some(text) = private_file::read(&self.list)? else {
            return Ok(Saved::default());
        };
        if serde_json::from_str::<Format>(&text)?.format > FORMAT {
            return Err(StoreFailure::Newer);
        }
        let file: File = serde_json::from_str(&text)?;
        let mut saved = file.saved;
        saved.computers.retain(is_named);
        Ok(saved)
    }

    /// Changes the list as it is on the disk now: the editor and the chat manager both do.
    /// Returns the new one.
    ///
    /// # Errors
    /// When it cannot be read or written; the old one stays then.
    pub fn change(&self, change: impl FnOnce(&mut Saved)) -> Result<Saved, StoreFailure> {
        creso_core::with_settings_lock(&self.list, || {
            let before = self.load()?;
            let mut saved = before.clone();
            change(&mut saved);
            if saved != before {
                self.save(&saved)?;
            }
            Ok(saved)
        })
    }

    fn save(&self, saved: &Saved) -> Result<(), StoreFailure> {
        let file = File {
            format: FORMAT,
            saved: saved.clone(),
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

    /// The introductions that wait for their computer.
    ///
    /// # Errors
    /// When they cannot be read.
    pub fn waiting(&self) -> Result<Vec<WaitingOffer>, StoreFailure> {
        let text = private_file::read(&self.tokens.join(WAITING_FILE))?;
        Ok(text.map_or_else(|| Ok(Vec::new()), |text| serde_json::from_str(&text))?)
    }

    /// Keeps the introductions that wait. They have tickets, so they lie with the tokens.
    ///
    /// # Errors
    /// When they cannot be written.
    pub fn keep_waiting(&self, waiting: &[WaitingOffer]) -> Result<(), StoreFailure> {
        if waiting.is_empty() {
            return Ok(private_file::remove(&self.tokens.join(WAITING_FILE))?);
        }
        let text = serde_json::to_vec_pretty(waiting)?;
        Ok(private_file::write(&self.tokens, WAITING_FILE, &text)?)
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
            host_id: None,
            introduces: false,
            pairings: 0,
            paired_at_secs: 0,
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
        assert_eq!(store.load()?, Saved::default());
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
        let mut list = Saved {
            computers: vec![first.clone(), second.clone()],
            folds,
            ..Saved::default()
        };
        let third = SavedComputer {
            id: "third".into(),
            ..second.clone()
        };
        list.put(third);
        list.remove("third");
        store.change(|saved| saved.clone_from(&list))?;
        assert_eq!(store.load()?, list);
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
        store.change(|saved| saved.folds.local = true)?;
        std::fs::write(&store.list, r#"{"format": 2, "machines": {}}"#)?;
        assert!(matches!(store.load(), Err(StoreFailure::Newer)));
        std::fs::write(&store.list, "{")?;
        assert!(matches!(store.load(), Err(StoreFailure::Damaged(_))));
        // An id must not lead out of the folder of the tokens.
        let stranger = r#"{"id": "../x", "name": "x", "address": "http://desk"}"#;
        let list = format!(r#"{{"format": 1, "computers": [{stranger}]}}"#);
        std::fs::write(&store.list, list)?;
        assert_eq!(store.load()?, Saved::default());
        Ok(())
    }
}
